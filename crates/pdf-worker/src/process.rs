use crate::wire::*;
use pdfx_contracts::{
    ErrorCode, PageIndex,
    stream::{Cursor, Envelope},
};
use std::{path::Path, process::Stdio};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdin, ChildStdout},
};
use uuid::Uuid;

fn internal(epoch: u32) -> Envelope {
    Envelope {
        v: 1,
        request_id: Uuid::new_v4().to_string(),
        stream_id: Uuid::new_v4().to_string(),
        epoch,
        seq: 0,
    }
}

fn broken(_: std::io::Error) -> ErrorCode {
    ErrorCode::StreamBroken
}

pub(super) struct Process {
    pub child: Child,
    input: ChildStdin,
    output: ChildStdout,
    pub loaded: Option<u32>,
}

impl Process {
    pub async fn start(exe: &Path, epoch: u32) -> Result<Self, ErrorCode> {
        let mut child = tokio::process::Command::new(exe)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| ErrorCode::IoFailed)?;
        let mut process = Self {
            input: child.stdin.take().unwrap(),
            output: child.stdout.take().unwrap(),
            child,
            loaded: None,
        };
        process.health(&internal(epoch)).await?;
        Ok(process)
    }

    async fn call(&mut self, key: &Envelope, body: Command, bytes: &[u8]) -> Reply {
        let mut cursor = Cursor::new(key)?;
        cursor.accept(key);
        let header = serde_json::to_vec(&Frame {
            envelope: key.clone(),
            body,
        })
        .map_err(|_| ErrorCode::BadInput)?;
        self.input
            .write_u32(header.len() as u32)
            .await
            .map_err(broken)?;
        self.input.write_all(&header).await.map_err(broken)?;
        self.input.write_all(bytes).await.map_err(broken)?;
        self.input.flush().await.map_err(broken)?;
        let size = self.output.read_u32().await.map_err(broken)? as usize;
        if size > HEADER_LIMIT {
            return Err(ErrorCode::ProtocolError);
        }
        let mut bytes = vec![0; size];
        self.output.read_exact(&mut bytes).await.map_err(broken)?;
        let frame: Frame<Reply> =
            serde_json::from_slice(&bytes).map_err(|_| ErrorCode::ProtocolError)?;
        if !cursor.accept(&frame.envelope) {
            return Err(ErrorCode::ProtocolError);
        }
        match frame.body {
            Err(ErrorCode::Cancelled) => Err(ErrorCode::ProtocolError),
            reply => reply,
        }
    }

    pub async fn health(&mut self, key: &Envelope) -> Result<(), ErrorCode> {
        match self.call(key, Command::Health, &[]).await? {
            Response::Ready => Ok(()),
            _ => Err(ErrorCode::ProtocolError),
        }
    }

    pub async fn open(
        &mut self,
        key: &Envelope,
        bytes: &[u8],
    ) -> Result<(Access, Vec<Page>), ErrorCode> {
        self.loaded = None;
        let Response::Opened { access, pages } = self
            .call(key, Command::Open { size: bytes.len() }, bytes)
            .await?
        else {
            return Err(ErrorCode::ProtocolError);
        };
        access.check()?;
        if pages.is_empty() || pages.len() > PAGE_LIMIT {
            return Err(ErrorCode::ProtocolError);
        }
        for (i, page) in pages.iter().enumerate() {
            page.validate(PageIndex::new(i as u32, pages.len() as u32)?)?;
        }
        self.loaded = Some(key.epoch);
        Ok((access, pages))
    }

    async fn restore(
        &mut self,
        key: &Envelope,
        bytes: &[u8],
        pages: &[Page],
    ) -> Result<(), ErrorCode> {
        if self.loaded != Some(key.epoch) {
            let (_, restored) = self.open(&internal(key.epoch), bytes).await?;
            if restored != pages {
                return Err(ErrorCode::DocChanged);
            }
        }
        Ok(())
    }

    pub async fn extract(
        &mut self,
        epoch: u32,
        index: u32,
        bytes: &[u8],
        pages: &[Page],
    ) -> Result<Extraction, ErrorCode> {
        let key = internal(epoch);
        self.restore(&key, bytes, pages).await?;
        match self
            .call(&key, Command::Extract { page_index: index }, &[])
            .await?
        {
            Response::Extracted { page_index, size }
                if page_index == index && size <= pdfx_paper::MAX_BYTES =>
            {
                let mut bytes = vec![0; size];
                self.output.read_exact(&mut bytes).await.map_err(broken)?;
                let extraction: Extraction = pdfx_paper::decode(&bytes)?;
                let Extraction { glyphs, features } = &extraction;
                let graphics = &features.graphics;
                if !features.valid(pages.len())
                    || graphics.len() > MAX_GRAPHICS
                    || graphics
                        .iter()
                        .any(|&b| pdfx_contracts::Rect::try_from(b).is_err())
                    || glyphs.len() > pdfx_paper::MAX_CHARS
                    || !glyphs.iter().all(|g| g.valid())
                    || !glyphs.windows(2).all(|w| w[0].raw < w[1].raw)
                {
                    return Err(ErrorCode::ProtocolError);
                }
                Ok(extraction)
            }
            _ => Err(ErrorCode::ProtocolError),
        }
    }

    pub async fn render(
        &mut self,
        key: &Envelope,
        args: Render,
        expected: Bitmap,
        bytes: &[u8],
        pages: &[Page],
    ) -> Result<(Bitmap, Vec<u8>), ErrorCode> {
        self.restore(key, bytes, pages).await?;
        match self.call(key, Command::Render(args), &[]).await? {
            Response::Rendered(bitmap) if bitmap == expected => {
                // Allocate from the independently checked local tile budget.
                // Leave room to prepend the IPC envelope in the same allocation.
                let size = (4 * bitmap.width * bitmap.height) as usize;
                let mut pixels = Vec::with_capacity(size + 1024);
                pixels.resize(size, 0);
                self.output.read_exact(&mut pixels).await.map_err(broken)?;
                Ok((bitmap, pixels))
            }
            _ => Err(ErrorCode::ProtocolError),
        }
    }

    pub async fn crop(
        &mut self,
        key: &Envelope,
        args: CropRequest,
        expected: Crop,
        bytes: &[u8],
        pages: &[Page],
    ) -> Result<(Crop, Vec<u8>), ErrorCode> {
        self.restore(key, bytes, pages).await?;
        match self.call(key, Command::Crop(args), &[]).await? {
            Response::Cropped(crop)
                if crop.page_index == expected.page_index
                    && crop.pixel_rect == expected.pixel_rect
                    && crop.width == expected.width
                    && crop.height == expected.height
                    && crop.byte_length <= 5 * 1024 * 1024 =>
            {
                let mut encoded = vec![0; crop.byte_length];
                self.output.read_exact(&mut encoded).await.map_err(broken)?;
                if encoded.len() < 24 || &encoded[..8] != b"\x89PNG\r\n\x1a\n" {
                    return Err(ErrorCode::ProtocolError);
                }
                Ok((crop, encoded))
            }
            _ => Err(ErrorCode::ProtocolError),
        }
    }
}

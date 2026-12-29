//! One owner per stream. Only a returned Some(Terminal) may be published.
//! The cancel acknowledgement is separate from the terminal event.
use crate::ErrorCode;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, MapAccess, Visitor, value::MapAccessDeserializer},
};

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    #[cfg_attr(test, ts(type = "1"))]
    pub v: u8,
    pub request_id: String,
    pub stream_id: String,
    pub epoch: u32,
    pub seq: u32,
}

// Deriving Deserialize directly also accepts positional arrays.
impl<'de> Deserialize<'de> for Envelope {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(remote = "Envelope", rename_all = "camelCase", deny_unknown_fields)]
        struct Fields {
            v: u8,
            request_id: String,
            stream_id: String,
            epoch: u32,
            seq: u32,
        }
        struct Named;
        impl<'de> Visitor<'de> for Named {
            type Value = Envelope;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an envelope object")
            }
            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Envelope, M::Error> {
                let frame = Fields::deserialize(MapAccessDeserializer::new(map))?;
                if !frame.valid() {
                    return Err(de::Error::custom("invalid envelope"));
                }
                Ok(frame)
            }
        }
        deserializer.deserialize_map(Named)
    }
}

impl Envelope {
    pub fn valid(&self) -> bool {
        self.v == 1
            && [&self.request_id, &self.stream_id].iter().all(|s| {
                (1..=128).contains(&s.len())
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b))
            })
    }
}

/// Identity is established by the caller, never learned from a reply.
#[derive(Debug)]
pub struct Cursor(Option<Envelope>);

impl Cursor {
    pub fn new(first: &Envelope) -> Result<Self, ErrorCode> {
        if !first.valid() || first.seq != 0 {
            return Err(ErrorCode::BadInput);
        }
        Ok(Self(Some(first.clone())))
    }

    pub fn accept(&mut self, frame: &Envelope) -> bool {
        if self.0.as_ref() != Some(frame) {
            return false;
        }
        self.0 = frame.seq.checked_add(1).map(|seq| Envelope {
            seq,
            ..frame.clone()
        });
        true
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Running,
    Cancelling,
    Committing,
    Completed,
    Cancelled,
    Failed,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "Terminal"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
enum Record {
    Completed {
        #[cfg_attr(test, ts(type = "false"))]
        partial: bool,
    },
    Cancelled {
        #[cfg_attr(test, ts(type = "\"CANCELLED\""))]
        code: ErrorCode,
        partial: bool,
    },
    Failed {
        #[cfg_attr(test, ts(type = "Exclude<ErrorCode, \"CANCELLED\">"))]
        code: ErrorCode,
        partial: bool,
    },
}

// Keep input-only serde checks separate from the generated output binding.
impl<'de> Deserialize<'de> for Record {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "Record",
            tag = "state",
            rename_all = "lowercase",
            deny_unknown_fields
        )]
        enum Wire {
            Completed {
                partial: bool,
            },
            Cancelled {
                #[serde(deserialize_with = "string_code")]
                code: ErrorCode,
                partial: bool,
            },
            Failed {
                #[serde(deserialize_with = "string_code")]
                code: ErrorCode,
                partial: bool,
            },
        }
        Wire::deserialize(input)
    }
}

fn string_code<'de, D: Deserializer<'de>>(input: D) -> Result<ErrorCode, D::Error> {
    let code = String::deserialize(input)?;
    ErrorCode::deserialize(de::value::StringDeserializer::new(code))
}

/// Only validated wire records or Stream transitions can construct this type.
/// ```compile_fail
/// use pdfx_contracts::stream::Terminal;
/// let _ = Terminal::Completed { partial: true };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Record")]
pub struct Terminal(Record);

impl TryFrom<Record> for Terminal {
    type Error = &'static str;
    fn try_from(record: Record) -> Result<Self, Self::Error> {
        match record {
            Record::Completed { partial: false }
            | Record::Cancelled {
                code: ErrorCode::Cancelled,
                ..
            } => Ok(Self(record)),
            Record::Failed { code, .. } if code != ErrorCode::Cancelled => Ok(Self(record)),
            _ => Err("invalid terminal"),
        }
    }
}

#[cfg(test)]
pub(crate) fn terminal_decl(cfg: &ts_rs::Config) -> String {
    // Structural assignment in TS must also forbid a carried-over error code.
    <Record as ts_rs::TS>::decl(cfg).replace("partial: false,", "partial: false, code?: never,")
}

impl Terminal {
    pub fn state(self) -> State {
        match self.0 {
            Record::Completed { .. } => State::Completed,
            Record::Cancelled { .. } => State::Cancelled,
            Record::Failed { .. } => State::Failed,
        }
    }
}

#[derive(Debug, Default)]
pub struct Stream {
    phase: Phase,
    has_content: bool,
}

#[derive(Debug, Default)]
enum Phase {
    #[default]
    Running,
    Cancelling,
    Committing,
    Finished(Terminal),
}

impl Stream {
    pub fn state(&self) -> State {
        match self.phase {
            Phase::Running => State::Running,
            Phase::Cancelling => State::Cancelling,
            Phase::Committing => State::Committing,
            Phase::Finished(record) => record.state(),
        }
    }

    pub fn terminal(&self) -> Option<Terminal> {
        if let Phase::Finished(record) = self.phase {
            Some(record)
        } else {
            None
        }
    }

    pub fn accept_delta(&mut self) -> bool {
        if self.state() != State::Running {
            return false;
        }
        self.has_content = true;
        true
    }

    pub fn cancel(&mut self) -> bool {
        if self.state() != State::Running {
            return false;
        }
        self.phase = Phase::Cancelling;
        true
    }

    /// Called after the owner has stopped I/O and discarded pending materials.
    pub fn finish_cancel(&mut self) -> Option<Terminal> {
        if self.state() != State::Cancelling {
            return None;
        }
        self.finish(Record::Cancelled {
            code: ErrorCode::Cancelled,
            partial: self.has_content,
        })
    }

    pub fn begin_commit(&mut self) -> bool {
        if self.state() != State::Running {
            return false;
        }
        self.phase = Phase::Committing;
        true
    }

    /// Only a successful commit can produce completed.
    pub fn finish_commit(&mut self, result: Result<(), ErrorCode>) -> Option<Terminal> {
        if self.state() != State::Committing {
            return None;
        }
        match result {
            Err(ErrorCode::Cancelled) => None,
            Ok(()) => self.finish(Record::Completed { partial: false }),
            Err(code) => self.finish(Record::Failed {
                code,
                partial: self.has_content,
            }),
        }
    }

    /// A late transport failure cannot take ownership away from a commit.
    pub fn fail(&mut self, code: ErrorCode) -> Option<Terminal> {
        if code == ErrorCode::Cancelled || self.state() != State::Running {
            return None;
        }
        self.finish(Record::Failed {
            code,
            partial: self.has_content,
        })
    }

    fn finish(&mut self, record: Record) -> Option<Terminal> {
        let record = Terminal::try_from(record).ok()?;
        self.phase = Phase::Finished(record);
        Some(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_final(mut stream: Stream, record: Terminal) {
        assert!(!stream.accept_delta());
        assert!(!stream.cancel());
        assert!(!stream.begin_commit());
        assert_eq!(stream.finish_commit(Ok(())), None);
        assert_eq!(stream.fail(ErrorCode::Timeout), None);
        assert_eq!(stream.finish_cancel(), None);
        assert_eq!(stream.terminal(), Some(record));
    }

    #[test]
    fn cancellation_wins_before_commit() {
        let mut stream = Stream::default();
        assert!(stream.accept_delta());
        assert!(stream.cancel());
        assert!(!stream.cancel());
        assert_eq!(stream.terminal(), None);
        assert!(!stream.accept_delta());
        assert_eq!(stream.fail(ErrorCode::StreamBroken), None);
        assert!(!stream.begin_commit());
        let record = stream.finish_cancel().unwrap();
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/contracts.json")).unwrap();
        assert_eq!(serde_json::to_value(record).unwrap(), vectors["cancelled"]);
        check_final(stream, record);
    }

    #[test]
    fn commit_wins_but_can_still_fail() {
        for success in [true, false] {
            let mut stream = Stream::default();
            assert_eq!(stream.finish_commit(Ok(())), None);
            assert_eq!(stream.finish_cancel(), None);
            assert!(stream.accept_delta());
            assert!(stream.begin_commit());
            assert!(!stream.cancel());
            assert!(!stream.accept_delta());
            assert_eq!(stream.fail(ErrorCode::StreamBroken), None);
            let result = if success {
                Ok(())
            } else {
                Err(ErrorCode::IoFailed)
            };
            let record = stream.finish_commit(result).unwrap();
            assert_eq!(
                record.0,
                if success {
                    Record::Completed { partial: false }
                } else {
                    Record::Failed {
                        code: ErrorCode::IoFailed,
                        partial: true,
                    }
                }
            );
            check_final(stream, record);
        }
    }

    #[test]
    fn shuffled_terminal_races_have_one_winner() {
        let mut seed = 23u32;
        let mut wins = [0; 3];
        for _ in 0..1000 {
            let mut order = [0, 1, 2];
            for i in [2, 1] {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                order.swap(i, (seed >> 16) as usize % (i + 1));
            }
            let mut stream = Stream::default();
            assert!(stream.accept_delta());
            let mut emitted = Vec::new();
            for event in order {
                match event {
                    0 => {
                        stream.cancel();
                    }
                    1 => {
                        stream.begin_commit();
                    }
                    _ => emitted.extend(stream.fail(ErrorCode::IoFailed)),
                }
                assert!(!stream.accept_delta());
            }
            emitted.extend(stream.finish_cancel());
            emitted.extend(stream.finish_commit(Ok(())));
            assert_eq!(emitted.len(), 1);
            let expected = match order[0] {
                0 => Record::Cancelled {
                    code: ErrorCode::Cancelled,
                    partial: true,
                },
                1 => Record::Completed { partial: false },
                _ => Record::Failed {
                    code: ErrorCode::IoFailed,
                    partial: true,
                },
            };
            assert_eq!(emitted[0].0, expected);
            check_final(stream, emitted[0]);
            wins[order[0]] += 1;
        }
        assert!(wins.iter().all(|n| *n > 0));
        println!("cancel, commit, error wins: {wins:?}");
    }

    #[test]
    fn early_error_has_no_partial_text() {
        let mut stream = Stream::default();
        let record = stream.fail(ErrorCode::Offline).unwrap();
        assert_eq!(
            record.0,
            Record::Failed {
                code: ErrorCode::Offline,
                partial: false
            }
        );
        check_final(stream, record);
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;
    #[test]
    fn shared_rejections_are_atomic() {
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/contracts.json")).unwrap();
        let first: Envelope = serde_json::from_value(vectors["first"].clone()).unwrap();
        let mut cursor = Cursor::new(&first).unwrap();
        assert!(cursor.accept(&first));
        for value in vectors["rejected"].as_array().unwrap() {
            if let Ok(frame) = serde_json::from_value::<Envelope>(value.clone()) {
                assert!(!cursor.accept(&frame));
            }
        }
        assert!(cursor.accept(&Envelope { seq: 1, ..first }));
        for value in vectors["invalidTerminals"].as_array().unwrap() {
            assert!(serde_json::from_value::<Terminal>(value.clone()).is_err());
        }
        let mut stream = Stream::default();
        assert_eq!(stream.fail(ErrorCode::Cancelled), None);
        assert!(stream.begin_commit());
        assert_eq!(stream.finish_commit(Err(ErrorCode::Cancelled)), None);
        assert_eq!(stream.state(), State::Committing);
        assert!(stream.finish_commit(Ok(())).is_some());
    }
}

import { useEffect, useRef, type ReactNode } from "react";

// Decode verified PNG bytes locally. No remote image URLs or model-supplied HTML.
export function CropOriginal({ bytes }: { bytes: Uint8Array }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let disposed = false;
    void createImageBitmap(new Blob([bytes.slice()], { type: "image/png" })).then(bitmap => {
      const canvas = ref.current;
      if (canvas && !disposed) {
        canvas.width = bitmap.width;
        canvas.height = bitmap.height;
        canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
      }
      bitmap.close();
    }).catch(() => { /* the original region remains visible on the PDF */ });
    return () => { disposed = true; };
  }, [bytes]);
  return <canvas ref={ref} role="img" aria-label="框选原图" />;
}

export function TranslatePanel({ original, result }: { original: ReactNode; result: ReactNode }) {
  return <div className="translate-columns">
    <div><h3>原文</h3>{original}</div>
    <div><h3>译文</h3>{result}</div>
  </div>;
}

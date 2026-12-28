import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { AcademicPanel } from "../src/reader/AcademicPanel";
import { geometryVersion } from "../src/ipc/region";
import "../src/reader/reader.css";

const doc = {
  docId: "sha256:" + "a".repeat(64), docHandle: "academic-handle", epoch: 4, pageCount: 3,
  name: "academic.pdf", lastPageIndex: 0,
  pages: Array.from({ length: 3 }, (_, pageIndex) => ({ pageIndex, geometryVersion, cropBox: [0, 0, 450, 1000], mediaBox: [0, 0, 450, 1000], userUnit: 1, pdfRotate: 0, width: 450, height: 1000 })),
};
const outline = {
  docId: doc.docId, pageCount: 3, parserVersion: "academic-structure-v1", geometryVersion: "visual-normalized-v1",
  pages: [0, 1, 2].map(pageIndex => ({ pageIndex, displayPage: pageIndex + 1 })),
  sections: [{ id: "section-1", title: "Introduction", level: 1, startPage: 1, endPage: 2, estimatedTokens: 700, bbox: [.1, .1, .9, .2], source: "pdf-outlines" }],
  references: [], mentions: [],
  entities: [
    { id: "figure-1", kind: "figure", label: "Figure", number: "1", caption: "Accuracy", pageIndex: 2, bbox: [.1, .2, .8, .6], captionBBox: [.1, .62, .8, .68], mentions: ["p0_b2"], confidence: .92 },
    { id: "figure-uncertain", kind: "figure", label: "Figure", number: "9", caption: "Unconfirmed", pageIndex: 0, bbox: [.1, .2, .8, .6], captionBBox: [.1, .62, .8, .68], mentions: [], confidence: .6 },
  ],
};

window.__TAURI_INTERNALS__ = { invoke: async command => {
  if (command === "get_document_outline") return outline;
  throw new Error(command);
} };

function App() {
  const [mode, setMode] = useState("agent");
  const [target, setTarget] = useState();
  useEffect(() => {
    const run = async () => {
      document.querySelector('[data-mode="outline"]').click();
      await new Promise(resolve => setTimeout(resolve, 80));
      document.querySelector(".academic-panel ol button").click();
      await new Promise(resolve => setTimeout(resolve, 20));
      const sectionPage = document.querySelector("output")?.dataset.page;
      document.querySelector('[data-mode="entities"]').click();
      await new Promise(resolve => setTimeout(resolve, 30));
      const [confirmed, uncertain] = document.querySelectorAll(".academic-panel ul button");
      confirmed.click();
      await new Promise(resolve => setTimeout(resolve, 20));
      const highlight = document.querySelector("output");
      if (!uncertain.disabled || sectionPage !== "1" || highlight?.dataset.page !== "2") throw new Error(`panel navigation failed ${uncertain.disabled} ${sectionPage} ${highlight?.dataset.page}`);
      document.body.dataset.result = "pass";
    };
    const timer = setTimeout(() => void run().catch(error => { document.body.dataset.result = "fail:" + error.message; }), 30);
    return () => clearTimeout(timer);
  }, []);
  return <main>
    <div className="sidebar-modes" role="group" aria-label="侧栏模式">
      <button data-mode="agent" aria-pressed={mode === "agent"} onClick={() => setMode("agent")}>AI 问答</button>
      <button data-mode="outline" aria-pressed={mode === "outline"} onClick={() => setMode("outline")}>目录</button>
      <button data-mode="entities" aria-pressed={mode === "entities"} onClick={() => setMode("entities")}>图表与公式</button>
    </div>
    {mode === "agent" && <p>Agent draft retained</p>}
    {mode !== "agent" && <AcademicPanel doc={doc} mode={mode} jump={setTarget} onModeChange={setMode} />}
    {target && <output data-page={target.pageIndex} data-bbox={target.bbox.join(",")}>highlight</output>}
  </main>;
}
createRoot(document.getElementById("root")).render(<App />);

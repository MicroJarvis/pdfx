import { createRoot } from "react-dom/client";
import { pageFixture } from "./page-fixture";
import { geometryVersion } from "../src/ipc/region";
import { loadAgentMessages, saveAgentMessages } from "../src/ipc/agent";
import { Reader } from "../src/reader/Reader";
import "../src/reader/reader.css";

const docA = "sha256:" + "a".repeat(64);
const docB = "sha256:" + "b".repeat(64);
const route = { origin: "http://offline.test", slot: "primary", modelId: "offline", protocol: "open-ai-responses" };
const pages = count => Array.from({ length: count }, (_, pageIndex) => ({
  pageIndex, geometryVersion, cropBox: [0, 0, 450, 1000], mediaBox: [0, 0, 450, 1000], userUnit: 1,
  pdfRotate: 0, width: 450, height: 1000,
}));
let metadataPatch;
const records = [
  { docId: docA, title: "Alpha", fileName: "alpha.pdf", pageCount: 5, pageIndex: 0, pathExists: true, hasCustomTitle: false, firstOpened: 1, lastOpened: 1 },
  { docId: docB, title: "Beta", fileName: "beta.pdf", pageCount: 3, pageIndex: 0, pathExists: true, hasCustomTitle: false, firstOpened: 1, lastOpened: 1 },
];
const reference = { id: "ref-a", label: "[1]", text: "Ada Lovelace, Analytical Engines and Reliable Evidence, 1843.", pageIndex: 4, bbox: [.08, .12, .92, .18], authors: ["Ada Lovelace"], year: 1843, mentions: ["m-confirm"], confidence: .94 };
const secondReference = { id: "ref-b", label: "[2]", text: "A second possible target.", pageIndex: 4, bbox: [.08, .2, .92, .26], authors: ["Grace Hopper"], year: 1952, mentions: ["m-ambiguous"], confidence: .96 };
const outline = docId => ({
  docId, pageCount: docId === docA ? 5 : 3, parserVersion: "academic-structure-v3", geometryVersion: "visual-normalized-v1",
  pages: pages(docId === docA ? 5 : 3).map(page => ({ pageIndex: page.pageIndex, displayPage: page.pageIndex + 1 })),
  sections: [{ id: "section-1", title: "Introduction", level: 1, startPage: 0, endPage: docId === docA ? 4 : 2, estimatedTokens: 500, bbox: [.08, .08, .92, .16], source: "pdf-outlines" }],
  references: docId === docA ? [reference, secondReference] : [],
  mentions: docId === docA ? [
    { id: "m-confirm", pageIndex: 0, text: "[1]", bbox: [.08, .1, .2, .14], referenceIds: ["ref-a"], confidence: .9, confirmed: true, method: "exact" },
    { id: "m-low", pageIndex: 0, text: "[low]", bbox: [.24, .1, .38, .14], referenceIds: ["ref-a"], confidence: .74, confirmed: true, method: "fuzzy" },
    { id: "m-unconfirmed", pageIndex: 0, text: "[?]", bbox: [.42, .1, .52, .14], referenceIds: ["ref-a"], confidence: .95, confirmed: false, method: "candidate" },
    { id: "m-ambiguous", pageIndex: 0, text: "[1,2]", bbox: [.56, .1, .72, .14], referenceIds: ["ref-a", "ref-b"], confidence: .95, confirmed: true, method: "ambiguous" },
    { id: "m-missing", pageIndex: 0, text: "[?missing]", bbox: [.76, .1, .94, .14], referenceIds: ["missing"], confidence: .96, confirmed: true, method: "unresolved" },
  ] : [],
  entities: docId === docA ? [
    { id: "figure-1", kind: "figure", label: "Figure", number: "1", caption: "Red source chart", pageIndex: 0, bbox: [.1, .42, .5, .62], captionBBox: [.1, .64, .5, .7], mentions: [], confidence: .94 },
    { id: "table-2", kind: "table", label: "Table", number: "2", caption: "Green source table", pageIndex: 1, bbox: [.15, .24, .7, .45], captionBBox: [.15, .47, .7, .53], mentions: [], confidence: .93 },
    { id: "equation-3", kind: "equation", label: "Equation", number: "3", caption: "Blue source equation", pageIndex: 2, bbox: [.2, .3, .8, .4], captionBBox: [.2, .42, .8, .46], mentions: [], confidence: .92 },
    { id: "uncertain", kind: "figure", label: "Figure", number: "9", caption: "Unconfirmed", pageIndex: 0, bbox: [.55, .42, .9, .6], captionBBox: [.55, .62, .9, .68], mentions: [], confidence: .6 },
  ] : [],
});
const pngs = {
  red: Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAYAAAAECAYAAACtBE5DAAAAEklEQVR4nGO4Y2T0HxtmoJ4EAINeNemuMyu2AAAAAElFTkSuQmCC"), c => c.charCodeAt(0)),
  green: Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAYAAAAECAYAAACtBE5DAAAAEklEQVR4nGPQWBX1HxtmoJ4EABAONAlB9YcmAAAAAElFTkSuQmCC"), c => c.charCodeAt(0)),
  blue: Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAYAAAAECAYAAACtBE5DAAAAEklEQVR4nGPQiLr0HxtmoJ4EAMIuN8lOFfJgAAAAAElFTkSuQmCC"), c => c.charCodeAt(0)),
  yellow: Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAYAAAAECAYAAACtBE5DAAAAEklEQVR4nGO4s0XjPzbMQD0JALyMQSnu6R6oAAAAAElFTkSuQmCC"), c => c.charCodeAt(0)),
};
function packet(key, data, bytes = []) {
  const header = new TextEncoder().encode(JSON.stringify({ envelope: { ...key, seq: 1 }, ok: true, error: null, terminal: { state: "completed", partial: false }, data }));
  const result = new Uint8Array(4 + header.length + bytes.length);
  new DataView(result.buffer).setUint32(0, header.length);
  result.set(header, 4);
  result.set(bytes, 4 + header.length);
  return result.buffer;
}
const raster = pageFixture(packet, geometryVersion, route);
let epoch = 10;
let pick = docA;
let holdCrop = false;
let failNextCrop = false;
let pendingCrop = [];
let cropSerial = 0;
const cropHistory = [];
const cropRequests = [];
const cancelRequests = [];
function cropMarker(input) {
  if (input.pageIndex === 1) return "green";
  if (input.pageIndex === 2) return "blue";
  if (input.bbox[0] > .12 && input.bbox[1] > .5) return "yellow";
  return "red";
}
function cropPacket(key, input, docId) {
  const marker = cropMarker(input);
  const bytes = pngs[marker];
  const binaryId = "crop-" + docId.slice(-1) + "-" + marker + "-" + (++cropSerial);
  cropHistory.push({ docId, pageIndex: input.pageIndex, bbox: input.bbox, marker, binaryId });
  return packet(key, { pageIndex: input.pageIndex, geometryVersion, binaryId, mime: "image/png", width: 120, height: 80,
    byteLength: bytes.length, pixelRect: [0, 0, 120, 80], bbox: input.bbox }, bytes);
}
const roots = [{ id: 1, name: "Reading" }, { id: 2, name: "Archive" }];
const callbacks = [];
let onChange;
const storedName = localStorage.getItem("moved");
if (storedName) records[0].fileName = storedName;
let missing = false;
let coldReads = 0;
window.isTauri = true;
window.__TAURI_INTERNALS__ = {
  transformCallback: callback => callbacks.push(callback) - 1,
  async invoke(command, args = {}) {
    switch (command) {
      case "document_epoch": return epoch;
      case "plugin:event|listen": onChange = callbacks[args.handler]; return 1;
      case "paper_library_directories": return structuredClone(roots);
      case "paper_library_remove_directory":
        roots.splice(roots.findIndex(root => root.id === args.id), 1);
        return structuredClone(records);
      case "paper_library_save_state": localStorage.setItem(args.docId, JSON.stringify(args.state)); return;
      case "paper_library_load_state":
        if (missing) return new Promise(() => {});
        return JSON.parse(localStorage.getItem(args.docId));
      case "paper_library_edit_metadata": {
        metadataPatch = args.edit;
        const { publishedYear, ...patch } = args.edit;
        if (publishedYear !== undefined) patch.publishedYear = publishedYear ? Number(publishedYear) : null;
        Object.assign(records.find(r => r.docId === args.docId), patch);
        return;
      }
      case "paper_library_set_author": records.find(r => r.docId === args.docId).author = args.author; return;
      case "paper_library_set_tags": records.find(r => r.docId === args.docId).tags = args.tags; return;
      case "paper_library_search":
        return args.query === "quasar" ? [{ ...records[0], matchSource: "body", matchSummary: "Late page quasar result" }] : [];
      case "paper_library_list": return structuredClone(records);
      case "paper_library_archive_root": return "/tmp/pdfx-library";
      case "paper_library_open_archive": return;
      case "paper_library_update_progress": return;
      case "paper_library_set_title": return;
      case "paper_library_remove": return;
      case "open_document": {
        const record = records.find(item => item.docId === (args.docId ?? pick));
        if (!record) throw new Error("CANCELLED");
        // Give each Alpha layout session its own page-zero evidence.
        if (record.docId === docA) {
          const id = "agent-backlink-" + args.key.epoch;
          const snapshot = { anchorId:id, docId:docA, epoch:args.key.epoch, pageIndex:0, geometryVersion,
            bbox:[.1,.1,.2,.2], parserVersion:"paper", textFingerprint:"fixture" };
          const text = "[[cite:" + id + "]]";
          saveAgentMessages(docA, [...loadAgentMessages(docA), { id, text, role:"assistant", createdAt:1,
            citations:[{evidenceId:id, state:"valid", snapshot, startByte:0, endByte:text.length}] }]);
        }
        return packet(args.key, { docHandle: "doc-" + (record.docId === docA ? "a" : "b") + "-" + (++epoch), docId: record.docId, name: record.fileName,
          pageCount: record.pageCount, lastPageIndex: record.pageIndex, pages: pages(record.pageCount) });
      }
      case "close_document": epoch++; return;
      case "annotations": {
        if (missing) throw new Error("NOT_FOUND");
        const docId = args.docHandle.includes("doc-a") ? docA : docB;
        const key = "notes-" + docId;
        if (args.update) localStorage.setItem(key, JSON.stringify({ ...args.update, revision: args.update.revision + 1 }));
        return { submission: args.submission, data: JSON.parse(localStorage.getItem(key)) ?? { docId, revision: 0, annotations: [] } };
      }
      case "get_document_outline":
        if (window.coldIndex && !coldReads++) throw "BUSY";
        return outline(args.docHandle.includes("doc-a") ? docA : docB);
      case "render_page": return raster.raster(args.key, args.args);
      case "index_viewport": if (window.coldIndex) {
        return { ready:true, pages:coldReads ? 5 : 1, error:null };
      }
      return { ready: true, pages: args.last - args.first + 1, error: null };
      case "crop_region": {
        cropRequests.push({ docHandle: args.docHandle, input: args.input });
        const docId = args.docHandle.includes("doc-a") ? docA : docB;
        if (failNextCrop && docId === docA) { failNextCrop = false; throw new Error("CROP_FAILED"); }
        if (holdCrop && docId === docA) { holdCrop = false; return new Promise(resolve => pendingCrop.push(() => resolve(cropPacket(args.key, args.input, docId)))); }
        return cropPacket(args.key, args.input, docId);
      }
      case "cancel_stream": cancelRequests.push(args.key); return true;
      case "select_text": throw new Error("NOT_FOUND");
      case "list_backlinks": return args.pageIndex === 0 ? ["agent-backlink-" + args.key.epoch] : [];
      case "translation_page": return { geometryVersion, pageIndex: args.pageIndex, route, blocks: [] };
      case "magpie_models": return { data: [] };
      case "magpie_probe": throw new Error("OFFLINE");
      case "magpie_load_settings": return { primary: {}, translation: {} };
      default: throw new Error("unexpected " + command);
    }
  },
};
window.fixture = {
  seed() {
    saveAgentMessages(docA, [{ id: "history", text: "Earlier answer", role: "assistant", createdAt: 1 }]);
    localStorage.setItem("notes-" + docA, JSON.stringify({ docId: docA, revision: 1, annotations: [{
      id: "note1", kind: "note", color: "mint", body: "Earlier annotation", excerpt: "",
      anchors: [{ pageIndex: 1, bbox: [0, 0, 1, 1], quads: [] }],
    }] }));
  },
  missing() { missing = true; },
  move(name) { localStorage.setItem("moved", name); records[0].fileName = name; onChange({}); },
  record() { return structuredClone(records[0]); },
  metadataPatch() { return structuredClone(metadataPatch); },
  update(data) { Object.assign(records[0], data); onChange({}); },
  state() { return JSON.parse(localStorage.getItem(docA)); },
  setPick(id) { pick = id; },
  holdCrop() { holdCrop = true; },
  failNextCrop() { failNextCrop = true; },
  releaseCrop() { holdCrop = false; const waiting = pendingCrop.splice(0); waiting.forEach(resolve => resolve()); },
  cropHistory() { return cropHistory.slice(); },
  cropRequests() { return cropRequests.slice(); },
  cancelRequests() { return cancelRequests.slice(); },
};
createRoot(document.getElementById("root")).render(<Reader />);

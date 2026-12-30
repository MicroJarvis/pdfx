import { redactEvidence, stripMarkers } from "./evidenceText";
import { cloneElement, createElement, isValidElement, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { AnchorHTMLAttributes, ReactNode } from "react";
import type { Nodes, Root } from "mdast";
import ReactMarkdown, { type Components } from "react-markdown";
import rehypeKatex from "rehype-katex";
import rehypeSanitize from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import {
  cancelAgent,
  contextPillInputs,
  activitySummary,
  formatPageRanges,
  loadAgentMessages,
  type AgentEvent,
  type AgentProcessItem,
  saveAgentMessages,
  startAgent,
  type AgentStoredMessage,
} from "../ipc/agent";
import {
  defaultAgentModel,
  endpointSourceLabel,
  fetchMagpieModels,
  loadMagpieSettings,
  modelLabel,
  probeMagpie,
  probeSyntheticVision,
  saveMagpieSettings,
  validateMagpieEndpoint,
  visualCapability,
  type Capability,
  type EndpointSource,
  type MagpieModel,
  type MagpieSettings,
  type Protocol,
} from "../ipc/magpie";
import { documentEpoch, type Document } from "../ipc/pdf";
import type { EvidencePill } from "../ipc/selection";
import { groundingTextParts, listBacklinks, type GroundedCitation } from "../ipc/grounding";

import type { AgentDraft } from "./DocumentTabs";

interface BacklinkAnswer {
  id: string;
  question: string;
  excerpt: string;
  evidence: string[];
}

export type PageBacklinks = Record<number, { page: number; answers: BacklinkAnswer[] }>;

// The native lookup validates the open handle but returns historical turn IDs
// by digest. Intersect them with the current grant before advertising a link.
async function pageBacklinks(doc: Document, currentPage: number, messages: AgentStoredMessage[]) {
  const pages = new Map<number, Map<string, BacklinkAnswer>>([[currentPage, new Map()]]);
  messages.forEach((answer, i) => {
    if (answer.role !== "assistant") return;
    for (const citation of answer.citations ?? []) {
      const hit = citation.snapshot;
      if (citation.state !== "valid" || !hit || hit.docId !== doc.docId || hit.epoch !== doc.epoch ||
          !Number.isInteger(hit.pageIndex) || hit.pageIndex < 0 || hit.pageIndex >= doc.pageCount) continue;
      let answers = pages.get(hit.pageIndex);
      if (!answers) {
        answers = new Map();
        pages.set(hit.pageIndex, answers);
      }
      let candidate = answers.get(answer.id);
      if (!candidate) {
        const question = messages[i - 1];
        candidate = { id: answer.id, question: question?.role === "user" ? question.text : "查看回答",
          excerpt: answer.text.split("[[cite:", 1)[0]!.slice(0, 100), evidence: [] };
        answers.set(answer.id, candidate);
      }
      candidate.evidence.push(citation.quote || citation.evidenceId);
    }
  });
  const result: PageBacklinks = {};
  await Promise.all([...pages].map(async ([page, candidates]) => {
    const ids = new Set(await listBacklinks(doc, page));
    const answers = [...candidates.values()].filter(answer => ids.has(answer.id));
    if (answers.length) result[page] = { page, answers };
  }));
  return result;
}

interface AgentSidebarProps {
  qualityHint?: string;
  selectRegion?: () => void;
  draft?: React.RefObject<AgentDraft>;
  doc: Document;
  documentTitle: string;
  currentPage: number;
  pills: EvidencePill[];
  removePill: (id: string) => void;
  onError: (error: unknown) => void;
  onCitation: (citation: GroundedCitation, messageId: string) => void;
  onAnnotate?: ((message: AgentStoredMessage) => void) | undefined;
  onBacklinks: (backlinks: PageBacklinks) => void;
  backlink: PageBacklinks[number] | undefined;
  dismissBacklink: () => void;
}

function errorText(error: unknown) {
  const code = error instanceof Error ? error.message : String(error);
  switch (code) {
    case "BAD_INPUT": return "Magpie 地址格式无效，未保存配置。";
    case "WRONG_SERVICE": return "连接到了非 Magpie 服务，未保存配置。";
    case "OFFLINE": return "Magpie 当前不可达，未保存配置。";
    case "AUTH_REQUIRED": return "Magpie 拒绝了请求，请检查授权，未保存配置。";
    case "TOOL_DENIED": return "当前会话未授权这项读取。";
    case "TOOL_LIMIT": return "已达到本轮工具读取上限。";
    case "CANCELLED": return "已停止本轮生成。";
    default: return code || "Agent 请求失败。";
  }
}

function messageId() {
  return crypto.randomUUID();
}

type SlotKey = "primary" | "translation";
type AgentView = "conversation" | "settings";

export function toggleAgentView(view: AgentView): AgentView {
  return view === "conversation" ? "settings" : "conversation";
}

export function isToolCapabilityUnconfirmed(capability: Capability | undefined): boolean {
  return capability === undefined || capability === "unknown";
}

type ToolCapabilitySelectionChange = "slot" | "model" | "protocol";

export function resetToolCapabilityOnSelectionChange(
  _previous: Capability | undefined,
  _change: ToolCapabilitySelectionChange,
): undefined {
  return undefined;
}

export function toolCapabilityNotice(capability: Capability | undefined, autoTools: boolean): string {
  if (!autoTools) return "当前已关闭文档读取，仅使用文档卡片与已附材料。";
  if (capability === "unsupported") return "当前模型未启用文档工具，回答仅使用已披露上下文。";
  if (isToolCapabilityUnconfirmed(capability)) return "当前模型的工具能力尚未确认，可在配置中重新检测。";
  return "";
}

const emptySettings: MagpieSettings = {
  primary: { modelId: null, protocol: null },
  translation: { modelId: null, protocol: null },
  endpoint: null,
};

function ImageMessage({ bytes }: { bytes: number[] }) {
  const url = useMemo(() => URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/png" })), [bytes]);
  useEffect(() => () => URL.revokeObjectURL(url), [url]);
  return <img className="agent-image" src={url} alt="工具返回的局部 PNG" />;
}

export function ActivityLog({ items }: { items: AgentProcessItem[] }) {
  if (!items.length) return null;
  return <details className="agent-process">
    <summary>{activitySummary(items)}</summary>
    <div className="agent-process-body">
      {items.map(item => {
        if (item.kind === "thinking" || item.kind === "note") {
          return <div key={item.id} className={`agent-process-text ${item.kind}`}>{item.text}</div>;
        }
        const pageText = formatPageRanges(item.disclosure?.pageIndices ?? []);
        const state = item.status === "pending" ? "正在读取" : item.status === "cancelled" ? "读取已取消" : item.status === "failed" ? "读取失败" : "已完成";
        return <div key={item.id} className="agent-process-tool">
          <div className="agent-process-tool-heading"><strong>{state} · {item.toolName ?? "本地工具"}</strong><span>{pageText || "当前文档"}</span></div>
          {item.text && <pre>{item.text}</pre>}
          {item.imageBytes && <ImageMessage bytes={item.imageBytes} />}
        </div>;
      })}
    </div>
  </details>;
}

export function AgentSettingsPanel({ children }: { children: ReactNode }) {
  return <div className="agent-settings-panel">{children}</div>;
}

function startsPrice(source: string, index: number): boolean {
  if (source[index - 1] === "\\" || source[index - 1] === "$") return false;
  const amount = /^\$\d+(?:,\d{3})*(?:\.\d+)?/.exec(source.slice(index));
  if (!amount) return false;

  // Keep numeric TeX, coefficients, and operators. A dash before another
  // dollar sign instead separates prices, as in "$100 - $200".
  const rest = source.slice(index + amount[0].length);
  if (/^[ \t]*[-+][ \t]*\$/.test(rest)) return true;
  return !/^(?:\$|[A-Za-z]|[ \t]*(?:[+*/=^_<>!|({-]|\\[A-Za-z]))/.test(rest);
}

/**
 * remark-math intentionally only recognizes dollar delimiters. Agent output
 * also commonly uses the TeX delimiters \(...\) and \[...\]. Convert those
 * delimiters before Markdown parsing while leaving code and grounding syntax
 * intact.
 */
export function normalizeLatexDelimiters(source: string): string {
  let output = "";
  let index = 0;
  let fence: string | undefined;
  let inlineCodeFence: string | undefined;
  while (index < source.length) {
    if (fence) {
      const lineEnd = source.indexOf("\n", index);
      const end = lineEnd < 0 ? source.length : lineEnd;
      const line = source.slice(index, end);
      if (line.trimStart().startsWith(fence)) fence = undefined;
      output += source.slice(index, end);
      if (lineEnd < 0) break;
      output += "\n";
      index = end + 1;
      continue;
    }
    if (inlineCodeFence) {
      if (source.startsWith(inlineCodeFence, index)) {
        output += inlineCodeFence;
        index += inlineCodeFence.length;
        inlineCodeFence = undefined;
      } else {
        output += source[index];
        index += 1;
      }
      continue;
    }
    if (source.startsWith("[[", index)) {
      const end = source.indexOf("]]", index + 2);
      if (end >= 0) {
        output += source.slice(index, end + 2);
        index = end + 2;
        continue;
      }
    }
    if (source[index] === "`" || source[index] === "~") {
      let run = 1;
      while (source[index + run] === source[index]) run += 1;
      const marker = source.slice(index, index + run);
      const lineStart = index === 0 || source[index - 1] === "\n";
      if (source[index] === "`" || (lineStart && run >= 3)) {
        if (lineStart && run >= 3) fence = marker;
        else inlineCodeFence = marker;
        output += marker;
        index += run;
        continue;
      }
    }
    if (source[index] === "$" && startsPrice(source, index)) {
      // Markdown consumes the escape before remark-math can pair this dollar.
      output += "\\$";
      index += 1;
      continue;
    }
    const delimiter = source.startsWith("\\[", index) ? "\\["
      : source.startsWith("\\(", index) ? "\\(" : undefined;
    if (delimiter) {
      const close = delimiter === "\\[" ? "\\]" : "\\)";
      const end = source.indexOf(close, index + delimiter.length);
      if (end >= 0) {
        const block = delimiter === "\\[";
        if (block && output.length > 0 && !output.endsWith("\n\n")) {
          output += output.endsWith("\n") ? "\n" : "\n\n";
        }
        const body = source.slice(index + delimiter.length, end);
        if (block) {
          output += body.startsWith("\n") || body.endsWith("\n") ? `$$${body}$$` : `$$\n${body}\n$$`;
        } else {
          output += `$${body}$`;
        }
        index = end + close.length;
        if (block && index < source.length && source[index] !== "\n") output += "\n\n";
        continue;
      }
      output += "\\\\";
      output += delimiter[1];
      index += delimiter.length;
      continue;
    }
    output += source[index];
    index += 1;
  }
  return output;
}

// Only touch Markdown prose. Code and math are separate nodes, and citation
// placeholders already refer to the original, unmodified message.
function remarkHideEvidenceIds() {
  function keep(node: Nodes, index: number, siblings: Nodes[]): boolean {
    if (node.type === "text") {
      const lines = node.value.split("\n");
      node.value = lines.flatMap((line, row) => {
        let clean = redactEvidence(stripMarkers(line));
        if (clean === line) return [line];
        if (row > 0 || index === 0) clean = clean.trimStart();
        if (row < lines.length - 1 || index === siblings.length - 1) clean = clean.trimEnd();
        if (!clean) return [];
        return [clean.replace(/[ \t]{2,}/g, " ").replace(/[ \t]+(?=[，。；！？、])/g, "")];
      }).join("\n");
      return node.value.length > 0;
    }
    if ("children" in node) {
      node.children = node.children.filter(keep);
      if (node.type === "paragraph") return node.children.length > 0;
    }
    return true;
  }
  return (tree: Root) => { tree.children = tree.children.filter(keep); };
}

export function MessageText({ message, onCitation }: { message: AgentStoredMessage; onCitation: AgentSidebarProps["onCitation"] }) {
  if (message.role !== "assistant") {
    return <p>{message.text}</p>;
  }
  const parts = groundingTextParts(message.text, message.citations ?? []);
  const citations = parts.filter(part => part.kind === "citation");
  let citationSourceIndex = 0;
  const source = parts.map(part => part.kind === "text"
    ? part.text
    : `\uE000PDFXCITE${citationSourceIndex++}\uE001`).join("");
  const marker = /\uE000PDFXCITE(\d+)\uE001/g;
  const renderChildren = (children: ReactNode): ReactNode => {
    if (Array.isArray(children)) {
      const rendered = children.map(child => renderChildren(child));
      return rendered.length === 1 ? rendered[0] : rendered;
    }
    if (typeof children === "string") {
      const nodes: ReactNode[] = [];
      let cursor = 0;
      for (const match of children.matchAll(marker)) {
        if (match.index === undefined) continue;
        if (match.index > cursor) nodes.push(children.slice(cursor, match.index));
        const index = Number(match[1]);
        const part = citations[index];
        if (part) {
          const { citation, label } = part;
          const className = `grounding-citation ${citation.state}`;
          nodes.push(citation.state === "valid" && citation.snapshot
            ? <button key={`citation-${index}`} type="button" className={className}
                title={citation.reason ?? label} onClick={() => onCitation(citation, message.id)}>[{label}]</button>
            : <span key={`citation-${index}`} className={className} title={citation.reason ?? label}>[{label}]</span>);
        } else {
          nodes.push(match[0]);
        }
        cursor = match.index + match[0].length;
      }
      if (cursor < children.length) nodes.push(children.slice(cursor));
      return nodes.length ? nodes : children;
    }
    if (isValidElement(children)) {
      if (children.type === "code" || children.type === "pre") return children;
      const props = children.props as { children?: ReactNode };
      if (props.children === undefined) return children;
      return cloneElement(children, {}, renderChildren(props.children));
    }
    return children;
  };
  type MarkdownTag = "p" | "li" | "blockquote" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "strong" | "em" | "del" | "td" | "th";
  const withCitations = (Tag: MarkdownTag) => (props: { children?: ReactNode; [key: string]: unknown }) => {
    const { children, node: _node, ...rest } = props;
    return createElement(Tag, rest, renderChildren(children));
  };
  const components = {
    p: withCitations("p"),
    li: withCitations("li"),
    blockquote: withCitations("blockquote"),
    h1: withCitations("h1"),
    h2: withCitations("h2"),
    h3: withCitations("h3"),
    h4: withCitations("h4"),
    h5: withCitations("h5"),
    h6: withCitations("h6"),
    strong: withCitations("strong"),
    em: withCitations("em"),
    del: withCitations("del"),
    td: withCitations("td"),
    th: withCitations("th"),
  } as unknown as Components;
  return <SafeMarkdown source={source} prose={components} />;
}

export function SafeMarkdown({ source, prose }: { source: string; prose?: Components }) {
  const components: Components = {
    ...prose,
    img: () => null,
    a: ({ href, children, node: _node, ...props }: AnchorHTMLAttributes<HTMLAnchorElement> & { node?: unknown }) => {
      const safe = safeMarkdownUrl(href ?? "", "href");
      return safe ? <a {...props} href={safe} rel="noreferrer" target="_blank">{children}</a> : <>{children}</>;
    },
  };
  return <div className="agent-markdown">
    <ReactMarkdown remarkPlugins={[remarkGfm, remarkMath, ...(prose ? [remarkHideEvidenceIds] : [])]} rehypePlugins={[
      rehypeSanitize,
      [rehypeKatex, { strict: false, throwOnError: false, trust: false }],
    ]} skipHtml
      urlTransform={safeMarkdownUrl} components={components}>{normalizeLatexDelimiters(source)}</ReactMarkdown>
  </div>;
}

function safeMarkdownUrl(value: string, key: string) {
  try {
    const url = new URL(value, "https://pdfx.invalid");
    if (key === "src") return url.protocol === "https:" ? value : "";
    return ["http:", "https:", "mailto:"].includes(url.protocol) || value.startsWith("#") ? value : "";
  } catch {
    return "";
  }
}

export function AgentSidebar({
  qualityHint, selectRegion,
  doc,
  draft,
  documentTitle,
  currentPage,
  pills,
  removePill,
  onError,
  onCitation,
  onAnnotate,
  onBacklinks,
  backlink,
  dismissBacklink,
}: AgentSidebarProps) {
  const [messages, setMessages] = useState<AgentStoredMessage[]>(() => loadAgentMessages(doc.docId));
  const [question, setQuestion] = useState(() => draft?.current.question ?? "");
  const [models, setModels] = useState<MagpieModel[]>([]);
  const [settings, setSettings] = useState<MagpieSettings>(emptySettings);
  const [settingsReady, setSettingsReady] = useState(false);
  const [slot, setSlot] = useState<SlotKey>("primary");
  const [modelId, setModelId] = useState("");
  const [protocol, setProtocol] = useState<Protocol>("anthropic-messages");
  const [status, setStatus] = useState("未检测");
  const [endpointDraft, setEndpointDraft] = useState("");
  const [endpointError, setEndpointError] = useState("");
  const [endpointSaveStatus, setEndpointSaveStatus] = useState("未保存");
  const [effectiveEndpoint, setEffectiveEndpoint] = useState("");
  const [endpointSource, setEndpointSource] = useState<EndpointSource>();
  const [visionCapability, setVisionCapability] = useState<Capability>("unknown");
  const [toolCapability, setToolCapability] = useState<Capability>();
  const [magpieAvailable, setMagpieAvailable] = useState<boolean>();
  const [autoTools, setAutoTools] = useState(() => draft?.current.autoTools ?? false);
  const [imageGrant, setImageGrant] = useState("");
  const imageIds = pills.filter(p => p.image).map(p => p.id);
  const grantKey = JSON.stringify([doc.docHandle, doc.epoch, modelId, protocol, imageIds]);
  const sendImages = visionCapability === "supported" && imageGrant === grantKey;
  const [busy, setBusy] = useState(false);
  const [contextStatus, setContextStatus] = useState<"ready" | "building" | "unavailable">("ready");
  const [view, setView] = useState<AgentView>("conversation");
  const discovery = useRef<string | undefined>(undefined);
  const [discoveryError, setDiscoveryError] = useState("");
  const streamId = useRef<string | undefined>(undefined);
  const pendingRender = useRef<{ answerId: string; text: string; citations?: GroundedCitation[]; timer?: number } | undefined>(undefined);
  const sessionId = useMemo(() => `session-${doc.docId}`, [doc.docId]);
  const endRef = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    if (draft) draft.current = { question, autoTools };
  }, [question, autoTools, draft]);

  // Viewer is keyed by the native grant. Stop the old turn before another
  // Viewer can consume events, including when the file picker is cancelled.
  const latestMessages = useRef(messages);
  useLayoutEffect(() => { latestMessages.current = messages; }, [messages]);
  useLayoutEffect(() => () => {
    discovery.current = undefined;
    const pending = pendingRender.current;
    if (pending?.timer !== undefined) window.clearTimeout(pending.timer);
    const stream = streamId.current;
    if (!stream) return;
    streamId.current = undefined;
    void cancelAgent(stream).catch(() => {});
    saveAgentMessages(doc.docId, latestMessages.current.map(message => {
      if (message.role !== "assistant" || message !== latestMessages.current.at(-1)) return message;
      return {
        ...message,
        text: message.text + (pending?.text ?? ""),
        ...(pending?.citations ? { citations: pending.citations } : {}),
        ...(message.process ? { process: message.process.map(item => item.status === "pending"
          ? { ...item, status: "cancelled" as const } : item) } : {}),
      };
    }));
  }, [doc.docId, doc.docHandle, doc.epoch]);

  useEffect(() => {
    saveAgentMessages(doc.docId, messages);
    endRef.current?.scrollIntoView({ block: "nearest" });
    let active = true;
    void pageBacklinks(doc, currentPage, messages)
      .then(links => { if (active) onBacklinks(links); })
      .catch(error => {
        if (!active) return;
        onBacklinks({});
        onError(error);
      });
    return () => { active = false; };
  }, [doc, currentPage, messages, busy, onBacklinks, onError]);

  const chooser = useRef<HTMLDialogElement>(null);
  function revealAnswer(id: string) {
    chooser.current?.close();
    dismissBacklink();
    const answer = document.getElementById(`agent-message-${id}`);
    answer?.focus({ preventScroll: true });
    answer?.scrollIntoView({ block: "center" });
  }

  useEffect(() => {
    if (!backlink) return;
    if (view !== "conversation") setView("conversation");
    else if (backlink.answers.length === 1) revealAnswer(backlink.answers[0]!.id);
    else chooser.current?.showModal();
  }, [backlink, view]);

  function clearMagpieState(nextStatus: string) {
    setModels([]);
    setModelId("");
    setProtocol("anthropic-messages");
    setVisionCapability("unknown");
    setToolCapability(undefined);
    setMagpieAvailable(undefined);
    setEffectiveEndpoint("");
    setEndpointSource(undefined);
    setStatus(nextStatus);
  }

  async function refresh() {
    clearMagpieState("检测中…");
    try {
      const [hello, catalogue, settings] = await Promise.all([probeMagpie(), fetchMagpieModels(), loadMagpieSettings()]);
      setMagpieAvailable(true);
      setModels(catalogue.data);
      setEndpointDraft(settings.endpoint ?? "");
      setEndpointError("");
      setEffectiveEndpoint(hello.origin);
      setEndpointSource(hello.source);
      setSettingsReady(true);
      setDiscoveryError("");
      const configuredModel = settings[slot].modelId && catalogue.data.some(model => model.id === settings[slot].modelId)
        ? settings[slot].modelId : null;
      const fallback = configuredModel ? undefined : defaultAgentModel(catalogue.data, settings[slot].protocol ?? undefined);
      const preferred = configuredModel ?? fallback?.model.id ?? "";
      const resolvedSettings = settings[slot].modelId && !configuredModel
        ? { ...settings, [slot]: { ...settings[slot], modelId: null } }
        : settings;
      setSettings(resolvedSettings);
      setModelId(preferred);
      setProtocol(resolvedSettings[slot].protocol ?? fallback?.protocol ?? "anthropic-messages");
      const preferredModel = catalogue.data.find(model => model.id === preferred);
      setVisionCapability(preferredModel ? visualCapability(preferredModel) : "unknown");
      setToolCapability(undefined);
      setStatus(`已连接 · ${hello.hello.version}`);
    } catch (error) {
      clearMagpieState(errorText(error));
      setMagpieAvailable(false);
      setDiscoveryError(errorText(error));
    }
  }

  useEffect(() => {
    // Reading a paper (including cached translations) is fully local. Defer
    // service discovery to an explicit submission or opening settings.
    let active = true;
    void loadMagpieSettings().then(local => {
      if (!active) return;
      setSettings(local);
      setEndpointDraft(local.endpoint ?? "");
      setSettingsReady(true);
      if (local.primary.modelId) setModelId(local.primary.modelId);
      if (local.primary.protocol) setProtocol(local.primary.protocol);
    }).catch(() => { if (active) setMagpieAvailable(false); });
    return () => { active = false; };
  }, [doc.docId]);

  useEffect(() => {
    if (view === "settings" && !busy && magpieAvailable === undefined) void refresh();
  }, [view, busy]);

  function switchSlot(next: SlotKey) {
    setSlot(next);
    setDiscoveryError("");
    const fallback = settings[next].modelId ? undefined : defaultAgentModel(models, settings[next].protocol ?? undefined);
    const nextModel = settings[next].modelId ?? fallback?.model.id ?? "";
    setModelId(nextModel);
    setProtocol(settings[next].protocol ?? fallback?.protocol ?? "anthropic-messages");
    setToolCapability(resetToolCapabilityOnSelectionChange(toolCapability, "slot"));
    const nextModelInfo = models.find(model => model.id === nextModel);
    setVisionCapability(nextModelInfo ? visualCapability(nextModelInfo) : "unknown");
  }

  function persistSlot(patch: Partial<MagpieSettings[SlotKey]>) {
    const next: MagpieSettings = {
      ...settings,
      [slot]: { ...settings[slot], ...patch },
    };
    setSettings(next);
    void saveMagpieSettings(next).then(() => window.dispatchEvent(new Event("pdfx-translation-change"))).catch(onError);
  }

  async function persistEndpoint() {
    let endpoint: string | null;
    try {
      endpoint = validateMagpieEndpoint(endpointDraft);
    } catch (error) {
      setEndpointError(error instanceof Error ? error.message : String(error));
      setEndpointSaveStatus("未保存");
      return;
    }
    setEndpointError("");
    setEndpointSaveStatus("保存中…");
    const previousEndpoint = settings.endpoint ?? "";
    clearMagpieState("检测中…");
    try {
      if (endpoint !== null) await probeMagpie(endpoint);
      const next = { ...settings, endpoint };
      await saveMagpieSettings(next);
      setSettings(next);
      setEndpointDraft(endpoint ?? "");
      setEndpointSaveStatus("已保存");
      window.dispatchEvent(new Event("pdfx-translation-change"));
      await refresh();
    } catch (error) {
      clearMagpieState(errorText(error));
      setMagpieAvailable(false);
      setDiscoveryError(errorText(error));
      setEndpointDraft(previousEndpoint);
      setEndpointSaveStatus("保存失败");
      onError(error);
    }
  }

  function setVisionForModel(nextModelId: string) {
    const model = models.find(candidate => candidate.id === nextModelId);
    setVisionCapability(model ? visualCapability(model) : "unknown");
  }

  function updateMessage(id: string, update: (message: AgentStoredMessage) => AgentStoredMessage) {
    setMessages(old => old.map(message => message.id === id ? update(message) : message));
  }

  function appendProcess(answerId: string, item: AgentProcessItem) {
    updateMessage(answerId, message => {
      const process = [...(message.process ?? [])];
      const previous = process.at(-1);
      if (item.kind === "thinking" && previous?.kind === "thinking") {
        process[process.length - 1] = { ...previous, text: previous.text + item.text };
      } else {
        process.push(item);
      }
      return { ...message, process };
    });
  }

  function updateToolProcess(answerId: string, callId: string, update: (item: AgentProcessItem) => AgentProcessItem) {
    updateMessage(answerId, message => {
      const process = [...(message.process ?? [])];
      const index = process.findIndex(item => item.kind === "tool" && item.callId === callId);
      if (index < 0) return { ...message, process: [...process, update({ id: `tool-${callId}`, kind: "tool", callId, text: "", status: "pending" })] };
      process[index] = update(process[index]!);
      return { ...message, process };
    });
  }

  function flushPendingRender() {
    const pending = pendingRender.current;
    if (!pending) return;
    if (pending.timer !== undefined) window.clearTimeout(pending.timer);
    pendingRender.current = undefined;
    updateMessage(pending.answerId, message => ({
      ...message,
      text: message.text + pending.text,
      ...(pending.citations ? { citations: pending.citations } : {}),
    }));
  }

  function scheduleRender(answerId: string, text = "", citations?: GroundedCitation[]) {
    const pending = pendingRender.current;
    if (pending && pending.answerId === answerId) {
      pending.text += text;
      if (citations) pending.citations = citations;
    } else {
      pendingRender.current = citations ? { answerId, text, citations } : { answerId, text };
    }
    const current = pendingRender.current;
    if (current && current.timer === undefined) {
      current.timer = window.setTimeout(() => flushPendingRender(), 70);
    }
  }

  async function probeVision() {
    if (!modelId) return;
    setStatus("合成 PNG 探测中…");
    try {
      const result = await probeSyntheticVision(modelId, true, undefined, protocol);
      setVisionCapability(result.status === "supported" ? "supported" : result.status === "unsupported" ? "unsupported" : "unknown");
      setStatus(result.status === "supported" ? "视觉已验证" : result.status === "unsupported" ? "模型不支持视觉" : "视觉能力仍未知");
    } catch (error) {
      setVisionCapability("unknown");
      setStatus(errorText(error));
      onError(error);
    }
  }

  function consumeEvent(answerId: string, event: AgentEvent) {
    if (event.type === "accepted") {
      setVisionCapability(event.data.visionCapability);
      setToolCapability(event.data.toolCapability);
      const nextContextStatus = event.data.documentContext?.indexStatus ?? "ready";
      setContextStatus(nextContextStatus === "building" ? "building" : nextContextStatus === "unavailable" ? "unavailable" : "ready");
      setStatus(nextContextStatus === "building"
        ? "正在建立文档上下文…"
        : event.data.toolCapability === "supported" && autoTools ? "生成中 · 工具已启用" : "生成中 · 仅使用已披露上下文");
    } else if (event.type === "delta") {
      scheduleRender(answerId, event.data.text);
    } else if (event.type === "activity") {
      appendProcess(answerId, {
        id: messageId(),
        kind: event.data.kind === "limit" ? "note" : "thinking",
        text: event.data.text,
      });
    } else if (event.type === "tool_pending") {
      updateToolProcess(answerId, event.data.callId, item => ({
        ...item,
        kind: "tool",
        callId: event.data.callId,
        toolName: event.data.name,
        text: "",
        status: "pending",
        disclosure: event.data.disclosure,
      }));
    } else if (event.type === "tool_result") {
      updateToolProcess(answerId, event.data.callId, item => ({
        ...item,
        kind: "tool",
        callId: event.data.callId,
        toolName: event.data.name,
        text: event.data.output,
        status: "completed",
        disclosure: event.data.disclosure,
        ...(event.data.imageBytes ? { imageBytes: event.data.imageBytes } : {}),
      }));
    } else if (event.type === "grounding") {
      scheduleRender(answerId, "", event.data.citations);
    } else if (event.type === "terminal") {
      flushPendingRender();
      setStatus(event.data.state === "completed" ? "已完成" : errorText(event.data.code ?? event.data.state));
      const status = event.data.state === "cancelled" ? "cancelled" : event.data.state === "failed" ? "failed" : "completed";
      updateMessage(answerId, message => ({
        ...message,
        ...(message.process
          ? { process: message.process.map(item => item.kind === "tool" && item.status === "pending"
            ? { ...item, status, text: item.text || (status === "cancelled" ? "读取已取消" : "读取未完成") }
            : item) }
          : {}),
        ...(event.data.state === "failed" && event.data.code && event.data.code !== "TOOL_LIMIT"
          ? { text: `${message.text}\n\n[${event.data.code}]` }
          : {}),
      }));
    }
  }

  async function send() {
    const text = question.trim();
    if (!text || busy || discovery.current || streamId.current) return;
    const requestId = `agent-${messageId()}`;
    const nextStream = `stream-${messageId()}`;
    let selected = { modelId, protocol, visionCapability };
    setDiscoveryError("");
    setBusy(true);
    if (!modelId) {
      // Reserve the submit synchronously. Discovery is not a stream and must
      // neither consume the draft nor survive a cancelled or replaced grant.
      discovery.current = requestId;
      setStatus("正在查找可用模型…");
      try {
        const local = settingsReady ? settings : await loadMagpieSettings();
        if (discovery.current !== requestId) return;
        // magpie_models verifies /api/hello on the same loopback connection.
        const catalogue = await fetchMagpieModels();
        if (discovery.current !== requestId) return;
        const epoch = await documentEpoch();
        if (discovery.current !== requestId) return;
        if (epoch !== doc.epoch) throw new Error("STALE_HANDLE");
        const configured = local[slot];
        const choice = defaultAgentModel(configured.modelId
          ? catalogue.data.filter(m => m.id === configured.modelId) : catalogue.data, configured.protocol ?? protocol);
        if (!choice) throw new Error("NO_MODEL");
        selected = { modelId: choice.model.id, protocol: choice.protocol, visionCapability: visualCapability(choice.model) };
        setModels(catalogue.data);
        setMagpieAvailable(true);
        setModelId(selected.modelId);
        setProtocol(selected.protocol);
        setVisionCapability(selected.visionCapability);
        setToolCapability(undefined);
      } catch (e) {
        if (discovery.current !== requestId) return;
        const code = e instanceof Error ? e.message : String(e);
        const notice = code === "NO_MODEL" ? "Magpie 无可用模型，请检查配置后重试。"
          : code === "STALE_HANDLE" ? "文档已切换，请重新打开后发送。"
          : errorText(e) + " 请检查 Magpie 连接后重试。";
        setDiscoveryError(notice);
        setStatus(notice);
        setBusy(false);
        return;
      } finally {
        if (discovery.current === requestId) discovery.current = undefined;
      }
    }
    setImageGrant("");
    streamId.current = nextStream;
    const user: AgentStoredMessage = { id: messageId(), role: "user", text, createdAt: Date.now() };
    const answerId = messageId();
    const answer: AgentStoredMessage = { id: answerId, role: "assistant", text: "", createdAt: Date.now() };
    setMessages(old => [...old, user, answer]);
    setQuestion("");
    setStatus("生成中…");
    let received = false;
    try {
      await startAgent({
        protocol: selected.protocol,
        modelId: selected.modelId,
        question: text,
        confirmedImages: sendImages ? imageIds : [],
        contextPills: contextPillInputs(pills, doc.docId, sendImages ? selected.visionCapability : "unsupported"),
        sessionId,
        docHandle: doc.docHandle,
        currentPage,
        autoTools,
        maxToolSteps: 6,
        requestId,
        streamId: nextStream,
        epoch: doc.epoch,
        messageId: answerId,
      }, event => {
        received = true;
        if (streamId.current !== nextStream) return;
        // Restore only after the current stream has lost the completion race.
        // Image consent remains one-shot even when retrying the same question.
        if (event.type === "terminal" && event.data.state !== "completed") setQuestion(question);
        consumeEvent(answerId, event);
      });
    } catch (error) {
      if (streamId.current !== nextStream) return;
      // The native command verifies the catalogue again before accepting a
      // turn. If the service or model disappeared, restore the unsent draft.
      const code = error instanceof Error ? error.message : String(error);
      if (!received && ["OFFLINE", "NOT_FOUND", "WRONG_SERVICE", "AUTH_REQUIRED"].includes(code)) {
        setMessages(old => old.filter(m => m.id !== user.id && m.id !== answerId));
        setQuestion(question);
        if (!modelId) setModelId("");
        setMagpieAvailable(false);
        const notice = code === "NOT_FOUND" ? "模型不可用，请检查配置后重试。" : errorText(error) + " 请检查配置后重试。";
        setDiscoveryError(notice);
        setStatus(notice);
        return;
      }
      updateMessage(answerId, message => ({ ...message, text: `${message.text}\n\n[${errorText(error)}]` }));
      setStatus(errorText(error));
      onError(error);
    } finally {
      streamId.current = undefined;
      setBusy(false);
    }
  }

  async function stop() {
    if (discovery.current) {
      discovery.current = undefined;
      setBusy(false);
      setStatus("已停止");
      return;
    }
    const current = streamId.current;
    if (!current) return;
    // A terminal may win while cancellation is in flight. Never replace
    // the completed/cancelled outcome with a late "stopping" indication.
    setStatus("正在停止…");
    try {
      await cancelAgent(current);
    } catch (error) {
      if (streamId.current === current) setStatus(errorText(error));
      onError(error);
    }
  }

  const selectedModel = models.find(model => model.id === modelId);
  const modelSummary = selectedModel ? modelLabel(selectedModel) : modelId || "未配置模型";
  const permissionSummary = autoTools ? "仅当前文档" : "工具读取关闭";
  const toolCapabilityUnconfirmed = isToolCapabilityUnconfirmed(toolCapability);
  const configurationNotice = !settingsReady || magpieAvailable === false || !modelId || !autoTools || toolCapabilityUnconfirmed || toolCapability === "unsupported";
  const noticeText = !settingsReady || magpieAvailable === false
    ? "请在配置中检测 Magpie 并选择模型。"
    : !modelId
      ? "发送时将查找可用模型。"
      : toolCapabilityNotice(toolCapability, autoTools);
  const capabilityText = (capability: Capability) => capability === "supported" ? "已支持" : capability === "unsupported" ? "不支持" : "未知";

  const settingsView = <AgentSettingsPanel>
    <div className="agent-settings-heading"><strong>Agent 配置</strong><small>配置只影响当前 Agent 会话，不改变 PDF 文件。</small></div>
    <div className="agent-controls">
      <label>槽位
        <select value={slot} onChange={event => switchSlot(event.target.value as SlotKey)} disabled={busy || !settingsReady}>
          <option value="primary">主力</option>
          <option value="translation">轻量 / 翻译</option>
        </select>
      </label>
      <label>{slot === "primary" ? "主力模型" : "轻量 / 翻译模型"}
        <select value={modelId} onChange={event => {
          const value = event.target.value;
          setModelId(value);
          setToolCapability(resetToolCapabilityOnSelectionChange(toolCapability, "model"));
          setVisionForModel(value);
          persistSlot({ modelId: value || null });
        }} disabled={busy || !settingsReady}>
          <option value="">请选择模型</option>
          {models.map(model => <option key={model.id} value={model.id}>{modelLabel(model)}</option>)}
        </select>
      </label>
      <label>协议
        <select value={protocol} onChange={event => {
          const value = event.target.value as Protocol;
          setProtocol(value);
          setToolCapability(resetToolCapabilityOnSelectionChange(toolCapability, "protocol"));
          setVisionForModel(modelId);
          persistSlot({ protocol: value });
        }} disabled={busy || !settingsReady}>
          <option value="anthropic-messages">Anthropic Messages</option>
          <option value="open-ai-responses">OpenAI Responses</option>
          <option value="open-ai-chat-completions">OpenAI Chat</option>
        </select>
      </label>
      <section className="agent-config-section">
        <label className="agent-toggle"><input type="checkbox" checked={autoTools} onChange={event => setAutoTools(event.target.checked)} disabled={busy} />允许 Agent 读取当前文档（仅限当前文档）</label>
        <small className={`agent-permission-note ${contextStatus}`}>
          {autoTools
            ? `已授权「${documentTitle}」的只读工具，禁止读取其他文档。`
            : "已关闭工具读取，仅依据文档卡片与用户已附材料。"}
        </small>
      </section>
      <section className="agent-config-section">
        <div className="agent-setting-row"><span>Magpie 连接</span><strong>{status}</strong></div>
        <label>本机地址 / 端口
          <input
            value={endpointDraft}
            placeholder="127.0.0.1:3425"
            aria-label="Magpie 地址"
            onChange={event => {
              const value = event.target.value;
              setEndpointDraft(value);
              try {
                validateMagpieEndpoint(value);
                setEndpointError("");
              } catch (error) {
                setEndpointError(error instanceof Error ? error.message : String(error));
              }
            }}
            disabled={busy || !settingsReady}
            aria-invalid={Boolean(endpointError)}
          />
        </label>
        {endpointError && <small className="agent-permission-note unavailable" role="alert">{endpointError}</small>}
        <div className="agent-setting-row"><span>实际生效地址</span><code>{effectiveEndpoint || "未检测"}</code></div>
        <div className="agent-setting-row"><span>EndpointSource</span><strong>{endpointSourceLabel(endpointSource)}</strong></div>
        <div className="agent-setting-row"><span>保存状态</span><strong>{endpointSaveStatus}</strong></div>
        <div className="agent-setting-actions">
          <button type="button" onClick={() => void persistEndpoint()} disabled={busy || !settingsReady || Boolean(endpointError)}>保存地址</button>
          <button type="button" onClick={() => void refresh()} disabled={busy}>检测 Magpie 连接与模型</button>
        </div>
      </section>
      <section className="agent-config-section">
        <div className="agent-setting-row"><span>视觉能力</span><strong>{capabilityText(visionCapability)}</strong></div>
        {visionCapability === "unknown" && pills.some(pill => Boolean(pill.image)) && <button type="button" onClick={() => void probeVision()} disabled={busy}>仅探测合成 PNG</button>}
        <small>未知能力只会使用固定内置合成 PNG 探测，不会发送用户截图。</small>
      </section>
    </div>
  </AgentSettingsPanel>;

  return <div className="agent-sidebar" aria-label="Agent 侧栏">
    {backlink && backlink.answers.length > 1 && <dialog ref={chooser} className="backlink-chooser"
      aria-label={`第 ${backlink.page + 1} 页关联问答`} onCancel={dismissBacklink}>
      <strong>第 {backlink.page + 1} 页 · 选择关联问答</strong>
      {backlink.answers.map(answer =>
        <button type="button" key={answer.id} data-answer={answer.id} onClick={() => revealAnswer(answer.id)}>
          {answer.question}
          <small>{answer.excerpt}</small>
          <small>证据 · {answer.evidence.join("、")}</small>
        </button>)}
      <button type="button" onClick={dismissBacklink}>关闭</button>
    </dialog>}
    <header className="agent-header">
      <div><strong>Agent</strong><small>{documentTitle} · {modelSummary} · {permissionSummary}</small></div>
      {view === "conversation"
        ? <button type="button" onClick={() => setView(toggleAgentView(view))}>配置</button>
        : <button type="button" onClick={() => setView(toggleAgentView(view))}>返回对话</button>}
    </header>
    {view === "settings" ? settingsView : <>
      {configurationNotice && <div className="agent-status-notice" role="status"><span>{discoveryError || noticeText}</span><button type="button" onClick={() => setView(toggleAgentView(view))}>打开配置</button></div>}
      {qualityHint && <div className="agent-status-notice" role="status"><span>{qualityHint}</span>
        <button type="button" onClick={selectRegion}>框选原图</button></div>}
      <div className="agent-pills" aria-label="已附材料">
        {imageIds.length > 0 && (visionCapability === "supported"
          ? <label><input type="checkbox" disabled={busy} checked={sendImages}
              onChange={event => setImageGrant(event.target.checked ? grantKey : "")} />
              仅本次允许 Magpie 向 {modelId} 转发当前文档的 {imageIds.length} 张截图</label>
          : <span>视觉能力未确认或不支持，截图仅本地预览</span>)}
        {pills.length ? pills.map(pill => <button key={pill.id} onClick={() => removePill(pill.id)} title="移除材料">{pill.image ? "截图" : "选区"} · P{pill.pageIndex + 1} ×</button>) : <span>未附原文或截图</span>}
      </div>
      <div className="agent-messages" aria-live="polite">
        {messages.map(message => <article tabIndex={-1} id={`agent-message-${message.id}`} key={message.id} className={`agent-message ${message.role}`}>
          <div className="agent-message-label">{message.role === "user" ? "你" : message.role === "tool" ? message.toolName ?? "本地工具" : "PDFX"}
            {message.role === "assistant" && message.text.trim() && <button type="button" className="annotate-answer"
              disabled={busy || !onAnnotate} onClick={() => onAnnotate?.(message)}>添加到批注</button>}
          </div>
          {message.role === "tool"
            ? <ActivityLog items={[{
              id: message.id,
              kind: "tool",
              text: message.text,
              status: "completed",
              ...(message.toolName ? { toolName: message.toolName } : {}),
              ...(message.disclosure ? { disclosure: message.disclosure } : {}),
              ...(message.imageBytes ? { imageBytes: message.imageBytes } : {}),
            }]} />
            : <><ActivityLog items={message.process ?? []} /><MessageText message={message} onCitation={onCitation} /></>}
          {message.disclosure && <small>披露 · {formatPageRanges(message.disclosure.pageIndices) || "当前文档"}</small>}
          {message.imageBytes && <ImageMessage bytes={message.imageBytes} />}
        </article>)}
        <div ref={endRef} />
      </div>
      <form className="agent-compose" onSubmit={event => { event.preventDefault(); void send(); }}>
        <textarea value={question} onChange={event => setQuestion(event.target.value)} disabled={busy} placeholder="只向当前文档提问…" rows={3} />
        <div><span>{pills.length} 个 Context Pills</span>
          {(status === errorText("CANCELLED") || status === "已停止") && <span role="status">{status}</span>}
          {busy ? <button key="stop" type="button" onClick={() => void stop()}>停止</button> : <button type="submit" disabled={!question.trim()}>发送</button>}</div>
      </form>
    </>}
  </div>;
}

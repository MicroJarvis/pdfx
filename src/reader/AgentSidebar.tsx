import { useEffect, useMemo, useRef, useState } from "react";
import {
  cancelAgent,
  contextPillInputs,
  loadAgentMessages,
  type AgentEvent,
  saveAgentMessages,
  startAgent,
  type AgentStoredMessage,
} from "../ipc/agent";
import {
  fetchMagpieModels,
  loadMagpieSettings,
  modelLabel,
  probeMagpie,
  probeSyntheticVision,
  saveMagpieSettings,
  visualCapability,
  type Capability,
  type MagpieModel,
  type MagpieSettings,
  type Protocol,
} from "../ipc/magpie";
import type { Document } from "../ipc/pdf";
import type { EvidencePill } from "../ipc/selection";
import { groundingTextParts, listBacklinks, type GroundedCitation } from "../ipc/grounding";

interface AgentSidebarProps {
  doc: Document;
  currentPage: number;
  pills: EvidencePill[];
  removePill: (id: string) => void;
  onError: (error: unknown) => void;
  onClose: () => void;
  onCitation: (citation: GroundedCitation, messageId: string) => void;
  onBacklinks: (backlinks: Record<number, string[]>) => void;
  focusMessageId: string | undefined;
}

function errorText(error: unknown) {
  const code = error instanceof Error ? error.message : String(error);
  switch (code) {
    case "WRONG_SERVICE": return "连接到了非 Magpie 服务。";
    case "OFFLINE": return "Magpie 当前不可达。";
    case "AUTH_REQUIRED": return "Magpie 拒绝了请求，请检查授权。";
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

const emptySettings: MagpieSettings = {
  primary: { modelId: null, protocol: null },
  translation: { modelId: null, protocol: null },
};

function ImageMessage({ bytes }: { bytes: number[] }) {
  const url = useMemo(() => URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/png" })), [bytes]);
  useEffect(() => () => URL.revokeObjectURL(url), [url]);
  return <img className="agent-image" src={url} alt="工具返回的局部 PNG" />;
}

export function MessageText({ message, onCitation }: { message: AgentStoredMessage; onCitation: AgentSidebarProps["onCitation"] }) {
  if (message.role !== "assistant" || !message.citations?.length) {
    return <p>{message.text}</p>;
  }
  return <p>{groundingTextParts(message.text, message.citations).map((part, index) => {
    if (part.kind === "text") return <span key={`${message.id}-text-${index}`}>{part.text}</span>;
    const className = `grounding-citation ${part.citation.state}`;
    if (part.citation.state !== "valid") {
      return <span key={`${message.id}-citation-${index}`} className={className} title={part.citation.reason ?? part.label}>
        [{part.label}]
      </span>;
    }
    return <button
      key={`${message.id}-citation-${index}`}
      type="button"
      className={className}
      title={part.citation.reason ?? part.label}
      onClick={() => onCitation(part.citation, message.id)}
    >[{part.label}]</button>;
  })}</p>;
}

export function AgentSidebar({
  doc,
  currentPage,
  pills,
  removePill,
  onError,
  onClose,
  onCitation,
  onBacklinks,
  focusMessageId,
}: AgentSidebarProps) {
  const [messages, setMessages] = useState<AgentStoredMessage[]>(() => loadAgentMessages(doc.docId));
  const [question, setQuestion] = useState("");
  const [models, setModels] = useState<MagpieModel[]>([]);
  const [settings, setSettings] = useState<MagpieSettings>(emptySettings);
  const [settingsReady, setSettingsReady] = useState(false);
  const [slot, setSlot] = useState<SlotKey>("primary");
  const [modelId, setModelId] = useState("");
  const [protocol, setProtocol] = useState<Protocol>("anthropic-messages");
  const [status, setStatus] = useState("未检测");
  const [visionCapability, setVisionCapability] = useState<Capability>("unknown");
  const [autoTools, setAutoTools] = useState(true);
  const [busy, setBusy] = useState(false);
  const streamId = useRef<string | undefined>(undefined);
  const sessionId = useMemo(() => `session-${doc.docId}`, [doc.docId]);
  const endRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setMessages(loadAgentMessages(doc.docId));
    setQuestion("");
    setStatus("未检测");
    setSettingsReady(false);
  }, [doc.docId]);

  useEffect(() => {
    saveAgentMessages(doc.docId, messages);
    endRef.current?.scrollIntoView({ block: "nearest" });
    let active = true;
    const pages = new Set<number>([currentPage]);
    for (const message of messages) {
      for (const citation of message.citations ?? []) {
        if (citation.state === "valid" && citation.snapshot && citation.snapshot.pageIndex < doc.pageCount) {
          pages.add(citation.snapshot.pageIndex);
        }
      }
    }
    void Promise.all([...pages].map(async page => [page, await listBacklinks(doc, page)] as const))
      .then(entries => {
        if (!active) return;
        const backlinks: Record<number, string[]> = {};
        for (const [page, messageIds] of entries) {
          if (messageIds.length) backlinks[page] = messageIds;
        }
        onBacklinks(backlinks);
      })
      .catch(error => {
        if (active) onError(error);
      });
    return () => { active = false; };
  }, [doc, currentPage, messages, busy, onBacklinks, onError]);

  useEffect(() => {
    if (!focusMessageId) return;
    document.getElementById(`agent-message-${focusMessageId}`)?.scrollIntoView({ block: "center" });
  }, [focusMessageId]);

  async function refresh() {
    setStatus("检测中…");
    try {
      const [hello, catalogue, settings] = await Promise.all([probeMagpie(), fetchMagpieModels(), loadMagpieSettings()]);
      setModels(catalogue.data);
      setSettings(settings);
      setSettingsReady(true);
      const preferred = settings[slot].modelId ?? catalogue.data[0]?.id ?? "";
      setModelId(preferred);
      setProtocol(settings[slot].protocol ?? "anthropic-messages");
      const preferredModel = catalogue.data.find(model => model.id === preferred);
      setVisionCapability(preferredModel ? visualCapability(preferredModel) : "unknown");
      setStatus(`已连接 · ${hello.hello.version}`);
    } catch (error) {
      setStatus(errorText(error));
      onError(error);
    }
  }

  useEffect(() => {
    void refresh();
  }, [doc.docId]);

  function switchSlot(next: SlotKey) {
    setSlot(next);
    const nextModel = settings[next].modelId ?? models[0]?.id ?? "";
    setModelId(nextModel);
    setProtocol(settings[next].protocol ?? "anthropic-messages");
    const nextModelInfo = models.find(model => model.id === nextModel);
    setVisionCapability(nextModelInfo ? visualCapability(nextModelInfo) : "unknown");
  }

  function persistSlot(patch: Partial<MagpieSettings[SlotKey]>) {
    const next: MagpieSettings = {
      ...settings,
      [slot]: { ...settings[slot], ...patch },
    };
    setSettings(next);
    void saveMagpieSettings(next).catch(onError);
  }

  function setVisionForModel(nextModelId: string) {
    const model = models.find(candidate => candidate.id === nextModelId);
    setVisionCapability(model ? visualCapability(model) : "unknown");
  }

  function updateMessage(id: string, update: (message: AgentStoredMessage) => AgentStoredMessage) {
    setMessages(old => old.map(message => message.id === id ? update(message) : message));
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
      setStatus(event.data.toolCapability === "supported" ? "生成中 · 工具已启用" : "生成中 · 工具已关闭");
    } else if (event.type === "delta") {
      updateMessage(answerId, message => ({ ...message, text: message.text + event.data.text }));
    } else if (event.type === "tool_pending") {
      setMessages(old => [...old, {
        id: messageId(),
        role: "tool",
        text: `正在读取 ${event.data.name} · ${event.data.disclosure.pageIndices.map(page => `P${page + 1}`).join(", ") || "当前文档"}`,
        toolName: event.data.name,
        disclosure: event.data.disclosure,
        createdAt: Date.now(),
      }]);
    } else if (event.type === "tool_result") {
      setMessages(old => [...old, {
        id: messageId(),
        role: "tool",
        text: `${event.data.name}\n${event.data.output}`,
        toolName: event.data.name,
        disclosure: event.data.disclosure,
        createdAt: Date.now(),
        ...(event.data.imageBytes ? { imageBytes: event.data.imageBytes } : {}),
      }]);
    } else if (event.type === "grounding") {
      updateMessage(answerId, message => ({ ...message, citations: event.data.citations }));
    } else if (event.type === "terminal") {
      setStatus(event.data.state === "completed" ? "已完成" : errorText(event.data.code ?? event.data.state));
      if (event.data.state === "failed" && event.data.code) {
        updateMessage(answerId, message => ({ ...message, text: `${message.text}\n\n[${event.data.code}]` }));
      }
    }
  }

  async function send() {
    const text = question.trim();
    if (!text || busy || !modelId) return;
    const requestId = `agent-${messageId()}`;
    const nextStream = `stream-${messageId()}`;
    streamId.current = nextStream;
    const user: AgentStoredMessage = { id: messageId(), role: "user", text, createdAt: Date.now() };
    const answerId = messageId();
    const answer: AgentStoredMessage = { id: answerId, role: "assistant", text: "", createdAt: Date.now() };
    setMessages(old => [...old, user, answer]);
    setQuestion("");
    setBusy(true);
    setStatus("生成中…");
    try {
      await startAgent({
        protocol,
        modelId,
        question: text,
        contextPills: contextPillInputs(pills, doc.docId, visionCapability),
        sessionId,
        docHandle: doc.docHandle,
        currentPage,
        autoTools,
        maxToolSteps: 6,
        requestId,
        streamId: nextStream,
        epoch: doc.epoch,
        messageId: answerId,
      }, event => consumeEvent(answerId, event));
    } catch (error) {
      updateMessage(answerId, message => ({ ...message, text: `${message.text}\n\n[${errorText(error)}]` }));
      setStatus(errorText(error));
      onError(error);
    } finally {
      streamId.current = undefined;
      setBusy(false);
    }
  }

  async function stop() {
    const current = streamId.current;
    if (!current) return;
    await cancelAgent(current).catch(onError);
    setStatus("正在停止…");
  }

  return <div className="agent-sidebar" aria-label="Agent 侧栏">
    <header className="agent-header">
      <div><strong>Agent</strong><small>{status}</small></div>
      <button type="button" onClick={onClose}>收起</button>
      <button onClick={() => void refresh()} disabled={busy}>检测</button>
    </header>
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
          setVisionForModel(modelId);
          persistSlot({ protocol: value });
        }} disabled={busy || !settingsReady}>
          <option value="anthropic-messages">Anthropic Messages</option>
          <option value="open-ai-responses">OpenAI Responses</option>
          <option value="open-ai-chat-completions">OpenAI Chat</option>
        </select>
      </label>
      <label className="agent-toggle"><input type="checkbox" checked={autoTools} onChange={event => setAutoTools(event.target.checked)} disabled={busy} />允许本轮自动只读取证</label>
      <div className="agent-vision">
        <span>视觉能力 · {visionCapability === "supported" ? "已支持" : visionCapability === "unsupported" ? "不支持" : "未知"}</span>
        {visionCapability === "unknown" && pills.some(pill => Boolean(pill.image)) && <button type="button" onClick={() => void probeVision()} disabled={busy}>仅探测合成 PNG</button>}
      </div>
    </div>
    <div className="agent-pills" aria-label="已附材料">
      {pills.length ? pills.map(pill => <button key={pill.id} onClick={() => removePill(pill.id)} title="移除材料">{pill.image ? "截图" : "选区"} · P{pill.pageIndex + 1} ×</button>) : <span>未附原文或截图</span>}
    </div>
    <div className="agent-messages" aria-live="polite">
      {messages.map(message => <article id={`agent-message-${message.id}`} key={message.id} className={`agent-message ${message.role}`}>
        <div className="agent-message-label">{message.role === "user" ? "你" : message.role === "tool" ? message.toolName ?? "本地工具" : "PDFX"}</div>
        <MessageText message={message} onCitation={onCitation} />
        {message.disclosure && <small>披露 · {message.disclosure.pageIndices.map(page => `PageIndex ${page} / P${page + 1}`).join("，") || "当前文档"}</small>}
        {message.imageBytes && <ImageMessage bytes={message.imageBytes} />}
      </article>)}
      <div ref={endRef} />
    </div>
    <form className="agent-compose" onSubmit={event => { event.preventDefault(); void send(); }}>
      <textarea value={question} onChange={event => setQuestion(event.target.value)} disabled={busy} placeholder="只向当前文档提问…" rows={3} />
      <div><span>{pills.length} 个 Context Pills</span>{busy ? <button type="button" onClick={() => void stop()}>停止</button> : <button type="submit" disabled={!question.trim() || !modelId}>发送</button>}</div>
    </form>
  </div>;
}

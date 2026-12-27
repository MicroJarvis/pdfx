import { useEffect, useMemo, useRef, useState } from "react";
import {
  cancelAgent,
  contextPillInput,
  loadAgentMessages,
  saveAgentMessages,
  startAgent,
  type AgentStoredMessage,
} from "../ipc/agent";
import {
  fetchMagpieModels,
  loadMagpieSettings,
  modelLabel,
  probeMagpie,
  saveMagpieSettings,
  type MagpieModel,
  type MagpieSettings,
  type Protocol,
} from "../ipc/magpie";
import type { Document } from "../ipc/pdf";
import type { EvidencePill } from "../ipc/selection";

interface AgentSidebarProps {
  doc: Document;
  currentPage: number;
  pills: EvidencePill[];
  removePill: (id: string) => void;
  onError: (error: unknown) => void;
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

export function AgentSidebar({ doc, currentPage, pills, removePill, onError }: AgentSidebarProps) {
  const [messages, setMessages] = useState<AgentStoredMessage[]>(() => loadAgentMessages(doc.docId));
  const [question, setQuestion] = useState("");
  const [models, setModels] = useState<MagpieModel[]>([]);
  const [settings, setSettings] = useState<MagpieSettings>(emptySettings);
  const [settingsReady, setSettingsReady] = useState(false);
  const [slot, setSlot] = useState<SlotKey>("primary");
  const [modelId, setModelId] = useState("");
  const [protocol, setProtocol] = useState<Protocol>("anthropic-messages");
  const [status, setStatus] = useState("未检测");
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
  }, [doc.docId, messages]);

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
    setModelId(settings[next].modelId ?? models[0]?.id ?? "");
    setProtocol(settings[next].protocol ?? "anthropic-messages");
  }

  function persistSlot(patch: Partial<MagpieSettings[SlotKey]>) {
    const next: MagpieSettings = {
      ...settings,
      [slot]: { ...settings[slot], ...patch },
    };
    setSettings(next);
    void saveMagpieSettings(next).catch(onError);
  }

  function updateMessage(id: string, update: (message: AgentStoredMessage) => AgentStoredMessage) {
    setMessages(old => old.map(message => message.id === id ? update(message) : message));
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
      const events = await startAgent({
        protocol,
        modelId,
        question: text,
        contextPills: pills.map(pill => contextPillInput(pill, doc.docId)),
        sessionId,
        docHandle: doc.docHandle,
        currentPage,
        autoTools,
        maxToolSteps: 6,
        requestId,
        streamId: nextStream,
        epoch: doc.epoch,
      });
      for (const event of events) {
        if (event.type === "delta") {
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
        } else if (event.type === "terminal") {
          setStatus(event.data.state === "completed" ? "已完成" : errorText(event.data.code ?? event.data.state));
          if (event.data.state === "failed" && event.data.code) {
            updateMessage(answerId, message => ({ ...message, text: `${message.text}\n\n[${event.data.code}]` }));
          }
        }
      }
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

  return <aside className="agent-sidebar" aria-label="Agent 侧栏">
    <header className="agent-header">
      <div><strong>Agent</strong><small>{status}</small></div>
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
          persistSlot({ protocol: value });
        }} disabled={busy || !settingsReady}>
          <option value="anthropic-messages">Anthropic Messages</option>
          <option value="open-ai-responses">OpenAI Responses</option>
          <option value="open-ai-chat-completions">OpenAI Chat</option>
        </select>
      </label>
      <label className="agent-toggle"><input type="checkbox" checked={autoTools} onChange={event => setAutoTools(event.target.checked)} disabled={busy} />允许本轮自动只读取证</label>
    </div>
    <div className="agent-pills" aria-label="已附材料">
      {pills.length ? pills.map(pill => <button key={pill.id} onClick={() => removePill(pill.id)} title="移除材料">{pill.image ? "截图" : "选区"} · P{pill.pageIndex + 1} ×</button>) : <span>未附原文或截图</span>}
    </div>
    <div className="agent-messages" aria-live="polite">
      {messages.map(message => <article key={message.id} className={`agent-message ${message.role}`}>
        <div className="agent-message-label">{message.role === "user" ? "你" : message.role === "tool" ? message.toolName ?? "本地工具" : "PDFX"}</div>
        <p>{message.text}</p>
        {message.disclosure && <small>披露 · {message.disclosure.pageIndices.map(page => `PageIndex ${page} / P${page + 1}`).join("，") || "当前文档"}</small>}
        {message.imageBytes && <ImageMessage bytes={message.imageBytes} />}
      </article>)}
      <div ref={endRef} />
    </div>
    <form className="agent-compose" onSubmit={event => { event.preventDefault(); void send(); }}>
      <textarea value={question} onChange={event => setQuestion(event.target.value)} disabled={busy} placeholder="只向当前文档提问…" rows={3} />
      <div><span>{pills.length} 个 Context Pills</span>{busy ? <button type="button" onClick={() => void stop()}>停止</button> : <button type="submit" disabled={!question.trim() || !modelId}>发送</button>}</div>
    </form>
  </aside>;
}

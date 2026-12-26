import type { Envelope, ErrorCode, Terminal } from "../../contracts/bindings";

const errors = {
  BAD_VERSION: true,
  BAD_INPUT: true,
  LIMIT: true,
  UNSUPPORTED: true,
  DENIED: true,
  PDF_LOCKED: true,
  STALE_HANDLE: true,
  DOC_CHANGED: true,
  GEOMETRY_UNSAFE: true,
  NOT_FOUND: true,
  AMBIGUOUS: true,
  STALE_ANCHOR: true,
  CONFLICT: true,
  BUSY: true,
  IO_FAILED: true,
  CORRUPT: true,
  MIGRATION_FAILED: true,
  OFFLINE: true,
  WRONG_SERVICE: true,
  AUTH_REQUIRED: true,
  RATE_LIMITED: true,
  TIMEOUT: true,
  STREAM_BROKEN: true,
  PROTOCOL_ERROR: true,
  CANCELLED: true,
  BACKPRESSURE: true,
  TOOL_DENIED: true,
  TOOL_INVALID: true,
  TOOL_LIMIT: true,
} satisfies Record<ErrorCode, true>;

export function isTerminal(value: unknown): value is Terminal {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const { state, code, partial } = value as Record<string, unknown>;
  const count = Object.keys(value).length;
  if (typeof partial !== "boolean") return false;
  if (state === "completed") return count === 2 && !partial;
  if (count !== 3 || typeof code !== "string") return false;
  return state === "cancelled" ? code === "CANCELLED" :
    state === "failed" && code !== "CANCELLED" && Object.hasOwn(errors, code);
}

export function isEnvelope(value: unknown): value is Envelope {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const { v, requestId, streamId, epoch, seq } = value as Envelope;
  return Object.keys(value).length === 5 && v === 1 &&
    [requestId, streamId].every(id => typeof id === "string" && /^[a-zA-Z0-9_:.-]{1,128}$/.test(id)) &&
    [epoch, seq].every(n => Number.isInteger(n) && n >= 0 && n <= 0xffff_ffff);
}

export function cursor(first: Envelope) {
  if (!isEnvelope(first) || first.seq !== 0) throw new TypeError("invalid first envelope");
  const { requestId, streamId, epoch } = first;
  let seq = 0;
  return (frame: unknown) => {
    if (!isEnvelope(frame) || frame.requestId !== requestId || frame.streamId !== streamId ||
        frame.epoch !== epoch || frame.seq !== seq) return false;
    seq++;
    return true;
  };
}

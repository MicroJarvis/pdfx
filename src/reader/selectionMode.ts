export type ReaderMode = "browse" | "text" | "region";
export type SelectableReaderMode = Exclude<ReaderMode, "browse">;

export function toggleReaderMode(current: ReaderMode, requested: SelectableReaderMode): ReaderMode {
  return current === requested ? "browse" : requested;
}

export function browseReaderMode(): ReaderMode {
  return "browse";
}

export function escapeReaderMode(current: ReaderMode): ReaderMode {
  return current === "browse" ? current : "browse";
}

export function isReaderModePressed(current: ReaderMode, requested: ReaderMode): boolean {
  return current === requested;
}

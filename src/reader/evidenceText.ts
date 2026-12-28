const uuid = "[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}";
const evidenceId = `(?:context_[0-9a-f]+_(?:current|first|home)|text_${uuid}_[0-9]+|crop_${uuid}|ctx_[a-z0-9_-]+|p[0-9]+_b[0-9]+)`;
const rawEvidence = new RegExp(
  String.raw`【[ \t]*${evidenceId}[ \t]*】|\[[ \t]*${evidenceId}[ \t]*\]|\b${evidenceId}\b`,
  "gi",
);

export function redactEvidence(line: string) {
  return line.replace(rawEvidence, "");
}

// Invalid, path-shaped and code-fenced markers are deliberately skipped by
// the grounding parser. Never copy their payload into a portable note.
export function stripMarkers(text: string) {
  return text
    .replace(/\[\[cite:[\s\S]*?(?:\]\]|$)/gi, "[未核实]")
    .replace(/(?:\[|【)\s*(?:cite:\s*)?(?:file:\/\/|\.{0,2}\/|[a-z]:[\\/]|\\\\)[^\]】\n]*(?:\]|】)/gi, "[未核实]");
}

export function answerBody(text: string) {
  return redactEvidence(stripMarkers(text)).trim();
}

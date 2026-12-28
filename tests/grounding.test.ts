import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { createElement } from "react";
import golden from "./golden-grounding.json";
import { CitationStreamParser, groundingTextParts, parseGroundingCitations, type GroundingEvidence } from "../src/ipc/grounding";
import { MessageText, normalizeLatexDelimiters } from "../src/reader/AgentSidebar";
import { geometryVersion, pageIndex } from "../src/ipc/region";

const evidence: GroundingEvidence = {
  evidenceId: "p4_b7",
  anchorId: "anchor-1",
  docId: "sha256:golden",
  epoch: 3,
  pageIndex: pageIndex(3, 10),
  geometryVersion,
  bbox: [0.1, 0.2, 0.8, 0.4],
  text: "Decouple view-dependent appearance from geometry",
  neighbors: ["decouple view dependent appearance from geometry"],
};

describe("M1 grounding golden samples", () => {
  it("declares compact samples for every required page and rotation class", () => {
    expect(golden.coordinateSpace).toBe("visual-normalized-v1");
    expect(golden.samples).toHaveLength(4);
    expect(golden.samples.some(sample => sample.name === "single-column")).toBe(true);
    expect(golden.samples.some(sample => sample.name === "two-column")).toBe(true);
    expect(golden.samples.some(sample => sample.name === "cross-page-selection")).toBe(true);
    expect(golden.samples.some(sample => sample.name === "formula-and-figure-crop")).toBe(true);
    expect(golden.samples.flatMap(sample => sample.rotations)).toEqual(expect.arrayContaining([0, 90, 180, 270]));
    for (const sample of golden.samples) {
      expect(sample.sha256).toMatch(/^[0-9a-f]{64}$/);
      expect(sample.targetPage).toBeGreaterThanOrEqual(0);
      expect(sample.bbox).toHaveLength(4);
      expect(sample.bbox.every(value => value >= 0 && value <= 1)).toBe(true);
    }
  });

  it("parses a citation split at every SSE boundary and records UTF-8 byte spans", () => {
    const parser = new CitationStreamParser();
    const answer = "结果：中文 [[cite:p4_b7|\"Decouple view-dependent appearance from geometry\"]]。";
    for (const chunk of [...answer]) parser.push(chunk);
    const parsed = parser.finish(new Map([[evidence.evidenceId, evidence]]), evidence.docId, evidence.epoch);
    expect(parsed.citations).toHaveLength(1);
    expect(parsed.citations[0]?.state).toBe("valid");
    expect(parsed.citations[0]?.startByte).toBe(new TextEncoder().encode("结果：中文 ").byteLength);
    expect(parsed.citations[0]?.endByte).toBe(new TextEncoder().encode("结果：中文 [[cite:p4_b7|\"Decouple view-dependent appearance from geometry\"]]").byteLength);
  });

  it("rejects forged, undisclosed, stale and ambiguous references without a jump target", () => {
    const records = new Map([[evidence.evidenceId, evidence]]);
    const parsed = parseGroundingCitations("[[cite:forged]] [[cite:p4_b7|\"missing\"]]", records, evidence.docId, evidence.epoch);
    expect(parsed.citations.map(citation => citation.state)).toEqual(["unverified", "unverified"]);
    const stale = parseGroundingCitations("[[cite:p4_b7]]", records, "sha256:other", evidence.epoch);
    expect(stale.citations[0]?.state).toBe("unverified");
    const ambiguous = { ...evidence, text: "same same", neighbors: [] };
    const result = parseGroundingCitations("[[cite:p4_b7|\"same\"]]", new Map([["p4_b7", ambiguous]]), evidence.docId, evidence.epoch);
    expect(result.citations[0]?.state).toBe("ambiguous");
  });

  it("resolves each ID in a multi-ID marker independently", () => {
    const parsed = parseGroundingCitations("[[cite:p4_b7,forged]]", new Map([[evidence.evidenceId, evidence]]), evidence.docId, evidence.epoch);
    expect(parsed.citations.map(citation => citation.state)).toEqual(["valid", "unverified"]);
  });

  it("keeps fenced citations as ordinary text and renders unverified citations grey", () => {
    const parsed = parseGroundingCitations("```md\n[[cite:p4_b7]]\n``` [[cite:forged]]", new Map([[evidence.evidenceId, evidence]]), evidence.docId, evidence.epoch);
    expect(parsed.citations).toHaveLength(1);
    expect(parsed.citations[0]?.state).toBe("unverified");
    const parts = groundingTextParts(parsed.renderedText, parsed.citations);
    expect(parts.some(part => part.kind === "citation" && part.citation.state === "unverified")).toBe(true);
  });

  it("skips single and multi-backtick inline code while preserving adjacent citations", () => {
    const text = "`[[cite:p4_b7]]` [[cite:p4_b7]] ``nested ` [[cite:p4_b7]]`` and [[cite:p4_b7]]";
    const parsed = parseGroundingCitations(text, new Map([[evidence.evidenceId, evidence]]), evidence.docId, evidence.epoch);
    expect(parsed.citations).toHaveLength(2);
    expect(parsed.citations.every(citation => citation.state === "valid")).toBe(true);
  });

  it("renders only valid citations as actionable buttons", () => {
    const message = {
      id: "answer-1",
      role: "assistant" as const,
      text: "[[cite:p4_b7]] [[cite:forged]]",
      createdAt: 1,
      citations: [
        parseGroundingCitations("[[cite:p4_b7]] [[cite:forged]]", new Map([[evidence.evidenceId, evidence]]), evidence.docId, evidence.epoch).citations[0]!,
        parseGroundingCitations("[[cite:p4_b7]] [[cite:forged]]", new Map([[evidence.evidenceId, evidence]]), evidence.docId, evidence.epoch).citations[1]!,
      ],
    };
    const markup = renderToStaticMarkup(createElement(MessageText, { message, onCitation: () => {} }));
    expect((markup.match(/<button/g) ?? []).length).toBe(1);
    expect(markup).toContain("grounding-citation unverified");
    expect(markup).toContain("[P4]");
    expect(markup).toContain("[未核实]");
    expect(markup).not.toMatch(/forged|p4_b7/);
  });

  it("parses and renders production text, crop, and entity evidence IDs", () => {
    const textId = "text_123e4567-e89b-12d3-a456-426614174000_12";
    const cropId = "crop_123e4567-e89b-12d3-a456-426614174000";
    const records = new Map<string, GroundingEvidence>([
      [textId, { ...evidence, evidenceId: textId, anchorId: textId }],
      [cropId, { ...evidence, evidenceId: cropId, anchorId: cropId, text: "" }],
      ["figure-1", { ...evidence, evidenceId: "figure-1", anchorId: "figure-1", text: "figure" }],
    ]);
    const text = "[[cite:" + textId + "]] [[cite:" + cropId + "]] [[cite:figure-1]]";
    const parsed = parseGroundingCitations(text, records, evidence.docId, evidence.epoch);
    expect(parsed.citations.map(citation => citation.state)).toEqual(["valid", "valid", "valid"]);
    const markup = renderToStaticMarkup(createElement(MessageText, {
      message: { id: "answer-production", role: "assistant", text, createdAt: 1, citations: parsed.citations },
      onCitation: () => {},
    }));
    expect((markup.match(/<button/g) ?? []).length).toBe(3);
    expect(markup.match(/\[P4\]/g)).toHaveLength(3);
    for (const id of records.keys()) expect(markup).not.toContain(id);
  });

  it("renders assistant Markdown while dropping raw HTML and unsafe URLs", () => {
    const markup = renderToStaticMarkup(createElement(MessageText, {
      message: {
        id: "markdown-answer",
        role: "assistant",
        text: "# Heading\n\n**bold**\n\n- one\n- two\n\n<script>alert(1)</script> [bad](javascript:alert(1)) ![image](data:image/png;base64,AAAA)",
        createdAt: 1,
      },
      onCitation: () => {},
    }));
    expect(markup).toContain("<h1>Heading</h1>");
    expect(markup).toContain("<strong>bold</strong>");
    expect(markup).toContain("<li>one</li>");
    expect(markup).not.toContain("<script");
    expect(markup).not.toContain("javascript:");
    expect(markup).not.toContain("data:image");
  });

  const renderMath = (text: string) => renderToStaticMarkup(createElement(MessageText, {
    message: { id: "math-price", role: "assistant", text, createdAt: 1 },
    onCitation: () => {},
  }));

  const hash = "ab0123ef".repeat(6);
  const uuid = "123e4567-e89b-12d3-a456-426614174000";
  it.each([
    `【context_${hash}_current】`, `【context_${hash}_first】`, `[context_${hash}_first]`,
    `【context_${hash}_home】`, `【text_${uuid}_0】`, `【crop_${uuid}】`, "【ctx_p3】", "【ctx_home】",
    "ctx_p1", `context_${hash}_current`, `text_${uuid}_12`, `crop_${uuid}`,
  ])("removes standalone, embedded and trailing %s from prose", raw => {
    const clean = "## 【核心结论】\n\n- 第一项\n- 第二项\n\n段落\n下一行\n\nleft right";
    const text = `## 【核心结论】 ${raw}\n\n${raw}\n\n- 第一项 ${raw}\n- 第二项\n\n段落\n${raw}\n下一行\n\nleft ${raw} right ${raw}`;
    expect(renderMath(text)).toBe(renderMath(clean));
  });

  it("keeps inline and fenced examples, math, and ordinary bracketed text intact", () => {
    const raw = `【context_${hash}_current】`;
    const examples = [
      `\`${raw}\` and \`\`a  \` ${raw}  b\`\``, "",
      "\`\`\`md", raw, "", "", "  【ctx_p1】  ", "\`\`\`", "",
      "~~~txt", raw, "[[cite:ctx_p1]]", "~~~~", "", "【核心结论】 $x^2$ 和 \\(y^2\\)", "", "$$", "z^2", "$$",
    ].join("\n");
    const markup = renderMath(examples + "\n\n" + raw);
    expect(markup).toBe(renderMath(examples));
    expect(markup.split(raw)).toHaveLength(5);
    expect(markup).toContain("\n\n\n  【ctx_p1】  \n");
    expect(markup).toContain("[[cite:ctx_p1]]");
    expect(markup).toContain("【核心结论】");
    expect(markup.match(/<annotation /g)).toHaveLength(3);
  });

  it("keeps a streamed marker inert until its grounding arrives", () => {
    const markup = renderMath("结论 [[cite:ctx_p3]]");
    expect(markup).toContain('<span class="grounding-citation unverified"');
    expect(markup).not.toMatch(/ctx_p3|<button/);
  });

  it("keeps grounded aliases and legacy citations clickable without displaying internal IDs", () => {
    const legacy = `context_${hash}_current`;
    const records = new Map(["ctx_p3", legacy].map(id => [id, {
      ...evidence, evidenceId: id, pageIndex: pageIndex(2, 5), text: "【ctx_p1】",
    }]));
    const text = `【${legacy}】 **结论** [[cite:ctx_p3|"【ctx_p1】"]] [[cite:${legacy}]] [[cite:ctx_p8]]`;
    const { citations } = parseGroundingCitations(text, records, evidence.docId, evidence.epoch);
    const markup = renderToStaticMarkup(createElement(MessageText, {
      message: { id: "answer-context", role: "assistant", text, createdAt: 1, citations },
      onCitation: () => {},
    }));
    expect(markup).toContain("<strong>结论</strong>");
    expect(markup.match(/<button/g)).toHaveLength(2);
    expect(markup.match(/\[P3\]/g)).toHaveLength(2);
    expect(markup).toContain('<span class="grounding-citation unverified"');
    expect(markup).not.toMatch(/context_|ctx_|anchor-1/);
    expect(citations[0]?.snapshot?.anchorId).toBe("anchor-1");
  });

  it.each(["$100", "$5.99", "$1,200.50", "$100–$200"])("keeps %s outside a following formula", price => {
    const markup = renderMath("Price " + price + " and formula $x^2$");
    expect(markup).toContain("Price " + price + ' and formula <span class="katex">');
    expect(markup.match(/<annotation[^>]*>.*?<\/annotation>/g)).toEqual([
      '<annotation encoding="application/x-tex">x^2</annotation>',
    ]);
  });

  it.each(["$100 and $200", "$5.99 and $100", "$100–$200", "$100 - $200"])("leaves %s as prose", text => {
    expect(renderMath(text)).toBe('<div class="agent-markdown"><p>' + text + "</p></div>");
  });

  it.each(["1 + 2 = 3", "2^n", "\\frac{1}{2}", "123", "2x", "3.5 - 1"])("preserves the formula %s", tex => {
    expect(renderMath("$" + tex + "$")).toContain('<annotation encoding="application/x-tex">' + tex + "</annotation>");
  });

  it("leaves amounts in code and citation quotes untouched while rendering adjacent math", () => {
    const protectedText = [
      "`$100 and $200`", "", "~~~txt", "$5.99 and $100", "~~~", "", '[[cite:p4_b7|"$100 and $200"]]',
    ].join("\n");
    expect(normalizeLatexDelimiters(protectedText)).toBe(protectedText);
    const text = protectedText + "\n\n$100 [[cite:p4_b7]] and \\(2^n\\)";
    const { citations } = parseGroundingCitations(text, new Map([[evidence.evidenceId, evidence]]), evidence.docId, evidence.epoch);
    const markup = renderToStaticMarkup(createElement(MessageText, {
      message: { id: "price-citation", role: "assistant", text, createdAt: 1, citations },
      onCitation: () => {},
    }));
    expect(markup).toContain("<code>$100 and $200</code>");
    expect(markup).toContain('<pre><code class="language-txt">$5.99 and $100');
    expect(markup).toContain("grounding-citation unverified");
    expect(markup).toContain('$100 <button type="button" class="grounding-citation valid"');
    expect(markup).toContain('<annotation encoding="application/x-tex">2^n</annotation>');
  });

  it("renders inline and block dollar-delimited formulas with KaTeX", () => {
    const markup = renderToStaticMarkup(createElement(MessageText, {
      message: { id: "math-dollar", role: "assistant", text: "Inline $a^2+b^2=c^2$\n\n$$\n\\int_0^1 x^2 dx\n$$", createdAt: 1 },
      onCitation: () => {},
    }));
    expect(markup).toContain("katex");
    expect(markup).toContain("katex-display");
    expect(markup).toContain("a^2+b^2=c^2");
  });

  it("normalizes backslash math delimiters without changing protected code", () => {
    const source = [
      "Inline \\(x+y\\) and block",
      "\\[",
      "\\frac{1}{2}",
      "\\]",
      "",
      "`\\(kept\\)`",
      "",
      "```tex",
      "\\[kept\\]",
      "```",
    ].join("\n");
    const normalized = normalizeLatexDelimiters(source);
    expect(normalized).toContain("Inline $x+y$");
    expect(normalized).toContain("$$\n\\frac{1}{2}\n$$");
    expect(normalized).toContain("`\\(kept\\)`");
    expect(normalized).toContain("```tex\n\\[kept\\]\n```");
  });

  it("renders \\(...\\) and \\[...\\] while preserving an unclosed delimiter", () => {
    const markup = renderToStaticMarkup(createElement(MessageText, {
      message: {
        id: "math-backslash",
        role: "assistant",
        text: ["\\(x\\) and", "\\[", "\\sum_{i=1}^n i", "\\]", "", "Unclosed \\(x+y"].join("\n"),
        createdAt: 1,
      },
      onCitation: () => {},
    }));
    expect(markup).toContain("katex");
    expect(markup).toContain("katex-display");
    expect(markup).toContain("Unclosed \\(x+y");
  });

  it("keeps formulas in fenced code inert and rejects unsafe formula HTML", () => {
    const markup = renderToStaticMarkup(createElement(MessageText, {
      message: {
        id: "math-xss",
        role: "assistant",
        text: "```tex\n$\\htmlClass{evil}{x}$\n```\n\n$\\href{javascript:alert(1)}{bad}$",
        createdAt: 1,
      },
      onCitation: () => {},
    }));
    expect(markup).toContain("<pre><code class=\"language-tex\">$\\htmlClass{evil}{x}$");
    expect(markup).not.toContain('href="javascript:');
    expect(markup).not.toContain('class="evil"');
  });

  it("keeps valid and invalid citations alongside rendered formulas", () => {
    const parsed = parseGroundingCitations("$x^2$ [[cite:p4_b7]] [[cite:forged]]", new Map([[evidence.evidenceId, evidence]]), evidence.docId, evidence.epoch);
    const markup = renderToStaticMarkup(createElement(MessageText, {
      message: { id: "math-citation", role: "assistant", text: parsed.renderedText, createdAt: 1, citations: parsed.citations },
      onCitation: () => {},
    }));
    expect(markup).toContain("katex");
    expect((markup.match(/<button/g) ?? []).length).toBe(1);
    expect(markup).toContain("grounding-citation unverified");
  });

  it("keeps citation markers inside inline code inert while rendering adjacent citations", () => {
    const text = "`[[cite:p4_b7]]` [[cite:p4_b7]]";
    const parsed = parseGroundingCitations(text, new Map([[evidence.evidenceId, evidence]]), evidence.docId, evidence.epoch);
    const markup = renderToStaticMarkup(createElement(MessageText, {
      message: { id: "markdown-citation", role: "assistant", text, createdAt: 1, citations: parsed.citations },
      onCitation: () => {},
    }));
    expect((markup.match(/<button/g) ?? []).length).toBe(1);
    expect(markup).toContain("<code>[[cite:p4_b7]]</code>");
  });
});

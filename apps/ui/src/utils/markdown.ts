export interface SourceCitation {
  url?: string | null;
  title?: string | null;
  name?: string | null;
  snippet?: string | null;
  cite_index?: number | null;
  site_name?: string | null;
}

export interface NormalizeMarkdownOptions {
  provider?: string;
  citations?: SourceCitation[];
  /** Hide trailing generated "**Источники:**" section when UI renders structured source cards. */
  stripTrailingSourcesBlock?: boolean;
}

const CITE_LINK_TITLE_PREFIX = "connectome-cite:";

/**
 * Allows standard web links plus Antigravity `file://` and `conversation://` links
 * while still rejecting `javascript:`, `vbscript:`, and `data:`.
 */
export function safeUrlTransform(url: string): string {
  const trimmed = url.trim();
  if (!trimmed) return "";
  if (trimmed.startsWith("#") || trimmed.startsWith("/") || trimmed.startsWith("./") || trimmed.startsWith("../")) {
    return trimmed;
  }
  const lower = trimmed.toLowerCase();
  if (
    lower.startsWith("http://") ||
    lower.startsWith("https://") ||
    lower.startsWith("mailto:") ||
    lower.startsWith("file://") ||
    lower.startsWith("conversation://")
  ) {
    return trimmed;
  }
  // Reject unknown/dangerous schemes (e.g. javascript:, data:, vbscript:)
  if (/^[a-z][a-z0-9+.-]*:/i.test(trimmed)) {
    return "";
  }
  return trimmed;
}

/**
 * Unwraps legacy Antigravity `<USER_REQUEST>`/`<ADDITIONAL_METADATA>`/`<USER_SETTINGS_CHANGE>`,
 * `<SYSTEM_MESSAGE>`, and `Created At:`/`Completed At:` headers for already-synced chats.
 */
export function cleanAntigravityWrappers(raw: string): string {
  if (!raw) return raw;
  let text = raw;

  if (text.includes("<USER_REQUEST>")) {
    const reqMatch = /<USER_REQUEST>([\s\S]*?)<\/USER_REQUEST>/.exec(text);
    if (reqMatch) {
      text = reqMatch[1]!.trim();
    }
  } else if (text.includes("<ADDITIONAL_METADATA>") || text.includes("<USER_SETTINGS_CHANGE>")) {
    text = text
      .replace(/<ADDITIONAL_METADATA>[\s\S]*?<\/ADDITIONAL_METADATA>/g, "")
      .replace(/<USER_SETTINGS_CHANGE>[\s\S]*?<\/USER_SETTINGS_CHANGE>/g, "")
      .trim();
  }

  if (text.includes("<SYSTEM_MESSAGE>")) {
    const closeIdx = text.lastIndexOf("</SYSTEM_MESSAGE>");
    const openIdx = closeIdx >= 0 ? text.lastIndexOf("<SYSTEM_MESSAGE>", closeIdx) : -1;
    if (openIdx >= 0 && closeIdx > openIdx) {
      const inner = text.slice(openIdx + "<SYSTEM_MESSAGE>".length, closeIdx).trim();
      const contentIdx = inner.indexOf(" content=");
      text = contentIdx >= 0 ? inner.slice(contentIdx + " content=".length).trim() : inner;
    }
  }

  return text.replace(/^(?:Created At:[^\n]*\n)?(?:Completed At:[^\n]*\n)?/, "").trimStart();
}

export function isCitationLinkTitle(title?: string): boolean {
  return Boolean(title && title.startsWith(CITE_LINK_TITLE_PREFIX));
}

export function extractCitationLinkTooltip(title?: string): string | undefined {
  if (!title || !title.startsWith(CITE_LINK_TITLE_PREFIX)) return title;
  return title.slice(CITE_LINK_TITLE_PREFIX.length).trim() || undefined;
}

function escapeMdTitle(raw: string): string {
  return raw.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\r?\n/g, " ").trim();
}

function safeHttpUrl(raw?: string | null): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (/^https?:\/\//i.test(trimmed)) return trimmed;
  return null;
}

function resolveCitationByIndex(
  citations: SourceCitation[] | undefined,
  index1Based: number,
): SourceCitation | null {
  if (!citations || citations.length === 0 || !Number.isFinite(index1Based) || index1Based <= 0) {
    return null;
  }
  const byCiteIndex = citations.find((c) => c.cite_index === index1Based);
  if (byCiteIndex) return byCiteIndex;
  return citations[index1Based - 1] ?? null;
}

function formatCitationLink(index: number, cit: SourceCitation | null): string {
  const url = safeHttpUrl(cit?.url);
  if (!url) return "";
  const label = (cit?.title || cit?.name || cit?.site_name || url).trim();
  const titleAttr = escapeMdTitle(`${CITE_LINK_TITLE_PREFIX} ${label}`);
  // Encode parentheses inside URLs so Markdown link syntax stays valid.
  const encodedUrl = url.replace(/\(/g, "%28").replace(/\)/g, "%29");
  return `[${index}](${encodedUrl} "${titleAttr}")`;
}

/**
 * Strips/converts ChatGPT Private Use Area tokens (`\uE200...\uE201`, `\uE203`, `\uE204`, `\uE206`, `\uE0C5`).
 */
function cleanChatGptPuaTokens(text: string, citations?: SourceCitation[]): string {
  if (!/[\uE000-\uF8FF]/.test(text)) return text;

  let out = text.replace(/\uE200([^\uE201]*)\uE201/g, (_full, inner: string) => {
    const parts = inner.split("\uE202");
    const kind = (parts[0] ?? "").trim();

    if (kind === "cite" || kind === "filecite") {
      // Optional inline match if citations carry matching turn ref
      const ref = (parts[1] ?? "").trim();
      if (citations && ref) {
        const idx = citations.findIndex(
          (c) =>
            (c.snippet && c.snippet.includes(ref)) ||
            (c.title && c.title.includes(ref)) ||
            (c.url && c.url.includes(ref)),
        );
        if (idx >= 0) {
          return formatCitationLink(idx + 1, citations[idx]!);
        }
      }
      return "";
    }
    if (kind === "i") {
      return "";
    }
    if (kind === "video") {
      const title = (parts[1] ?? "").trim();
      return title ? `«${title}»` : "";
    }
    if (kind === "navlist") {
      const heading = (parts[1] ?? "").trim();
      return heading ? `\n\n**${heading}**\n\n` : "";
    }
    if (kind === "product_entity") {
      const payload = (parts[1] ?? "").trim();
      try {
        const parsed = JSON.parse(payload);
        if (Array.isArray(parsed) && typeof parsed[1] === "string") {
          return parsed[1];
        }
      } catch {
        // Fallback below
      }
      return "";
    }
    // Entity/generic token: keep readable label if present as 2nd part (not turnN...)
    const label = (parts[1] ?? "").trim();
    if (label && !/^turn\d+/i.test(label) && !label.startsWith("[")) {
      return label;
    }
    return "";
  });

  // Remove standalone wrapper/separator PUA characters (e.g. \uE203...\uE204, \uE206, \uE0C5).
  out = out.replace(/[\uE200-\uE20F\uE0C5]/g, "");
  // Clean doubled spaces left before punctuation after removing inline cite tokens.
  out = out.replace(/ {2,}([.,;:!?)\]])/g, "$1");
  out = out.replace(/ ([.,;:!?])(?=\s|$)/g, "$1");
  return out;
}

/**
 * Converts DeepSeek `[citation:N]` and Perplexity `[N]` inline references into Markdown links.
 */
function transformInlineCitations(
  text: string,
  provider: string | undefined,
  citations: SourceCitation[] | undefined,
): string {
  let out = text;

  // DeepSeek `[citation:N]` markers
  if (out.includes("[citation:")) {
    out = out.replace(/\[citation:(\d+)\]/g, (_full, numStr: string) => {
      const n = Number.parseInt(numStr, 10);
      const cit = resolveCitationByIndex(citations, n);
      const link = formatCitationLink(n, cit);
      if (link) return link;
      // Without URL metadata, keep clean superscript-free bracketed number instead of raw `[citation:N]`.
      return `[${n}]`;
    });
  }

  // Perplexity inline `[N]` citations (only when we actually have matching citations metadata
  // and NOT followed by `(` or `:` which would be real Markdown links or definitions).
  if (
    provider === "perplexity" &&
    citations &&
    citations.length > 0 &&
    /\[\d+\]/.test(out)
  ) {
    out = out.replace(/\[(\d+)\](?![(:[\w])/g, (full, numStr: string) => {
      const n = Number.parseInt(numStr, 10);
      const cit = resolveCitationByIndex(citations, n);
      return formatCitationLink(n, cit) || full;
    });
  }

  return out;
}

/**
 * Converts LaTeX `\[ ... \]` and `\( ... \)` delimiters to `$$ ... $$` and `$ ... $`
 * for `remark-math`, while avoiding false positives on currency (`$100`) and shell vars (`$HOME`).
 */
function normalizeMathDelimiters(text: string): string {
  let out = text;

  // Block math: \[ ... \] (single- or multi-line)
  out = out.replace(/\\\[([\s\S]+?)\\\]/g, (_full, inner: string) => {
    const trimmed = inner.trim();
    if (!trimmed) return _full;
    return `\n\n$$\n${trimmed}\n$$\n\n`;
  });

  // Inline math: \( ... \)
  out = out.replace(/\\\(([\s\S]+?)\\\)/g, (_full, inner: string) => {
    const trimmed = inner.replace(/\s+/g, " ").trim();
    if (!trimmed) return _full;
    // Escape unescaped literal pipe inside table-safe inline math? Leave as-is for KaTeX.
    return `$${trimmed}$`;
  });

  // Avoid false-positive single-dollar math on currency amounts like "$100 and $200" or "$50/мес".
  // Only escape when `$` is immediately followed by digits (with optional commas/decimals)
  // AND followed by whitespace, currency/unit punctuation, or end-of-line — NOT math operators like `+`, `=`, `^`, `_`, `\`.
  out = out.replace(
    /(^|[^\\$\w])\$(\d+(?:[.,]\d{1,3})?)(?=\s|$|[.,;:!?)\]/%—–-])(?![ \t]*[+\-*/=^_<>\\])/gm,
    (_m, lead: string, num: string) => `${lead}\\$${num}`,
  );

  // Avoid false-positive math on shell environment variables like "$HOME and $PATH"
  // (2+ uppercase/digit/underscore chars, not immediately closed by `$`).
  out = out.replace(
    /(^|[^\\$\w])\$([A-Z][A-Z0-9_]{1,31})(?=\s|$|[.,;:!?)\]/])/gm,
    (_m, lead: string, name: string) => `${lead}\\$${name}`,
  );

  // Clean accidental blank lines if block math was right at start/end.
  return out;
}

function processNonCodeText(
  segment: string,
  options: NormalizeMarkdownOptions,
): string {
  let out = segment;
  out = cleanChatGptPuaTokens(out, options.citations);
  out = transformInlineCitations(out, options.provider, options.citations);
  out = normalizeMathDelimiters(out);
  return out;
}

/**
 * Splits a non-fenced text segment around inline code spans (preserving exact backtick run lengths)
 * and transforms only the prose outside inline code.
 */
function processOutsideInlineCode(
  chunk: string,
  options: NormalizeMarkdownOptions,
): string {
  let result = "";
  let i = 0;
  let plainStart = 0;

  while (i < chunk.length) {
    if (chunk[i] === "`") {
      // Count run of backticks
      let runEnd = i;
      while (runEnd < chunk.length && chunk[runEnd] === "`") runEnd++;
      const tickCount = runEnd - i;
      const needle = "`".repeat(tickCount);

      // Search for a matching closing run of EXACT length `tickCount`
      let search = runEnd;
      let closeIdx = -1;
      while (search < chunk.length) {
        const found = chunk.indexOf(needle, search);
        if (found === -1) break;
        // Make sure it's not part of a longer run of backticks
        const beforeOk = found === 0 || chunk[found - 1] !== "`";
        const afterEnd = found + tickCount;
        const afterOk = afterEnd >= chunk.length || chunk[afterEnd] !== "`";
        if (beforeOk && afterOk) {
          closeIdx = found;
          break;
        }
        // Skip full run
        search = found;
        while (search < chunk.length && chunk[search] === "`") search++;
      }

      if (closeIdx !== -1) {
        if (i > plainStart) {
          result += processNonCodeText(chunk.slice(plainStart, i), options);
        }
        result += chunk.slice(i, closeIdx + tickCount);
        i = closeIdx + tickCount;
        plainStart = i;
        continue;
      }
      // Unmatched backtick run: skip it verbatim
      i = runEnd;
      continue;
    }
    i++;
  }

  if (plainStart < chunk.length) {
    result += processNonCodeText(chunk.slice(plainStart), options);
  }
  return result;
}

/**
 * Strips the parser-appended trailing `---\n**Источники:**\n1. [...]` block when the UI
 * renders structured interactive citation cards from `node.metadata.citations`.
 */
function stripTrailingSourcesBlock(text: string): string {
  return text.replace(
    /\n{2,}---\n\*\*Источники:\*\*\n(?:\d+\.\s+[^\n]*\n?)+\s*$/,
    "",
  );
}

/**
 * Prepares message Markdown for faithful, safe rendering across DeepSeek, Perplexity,
 * ChatGPT, Antigravity, and Gemini without mutating code blocks or inline code spans.
 */
export function normalizeMarkdownForDisplay(
  raw: string,
  options: NormalizeMarkdownOptions = {},
): string {
  if (!raw) return raw;
  let source = raw;
  if (options.provider === "antigravity") {
    source = cleanAntigravityWrappers(source);
  }
  if (options.stripTrailingSourcesBlock && options.citations && options.citations.length > 0) {
    source = stripTrailingSourcesBlock(source);
  }

  // Walk line-by-line to respect fenced code blocks (```, ~~~, 4+ backticks, indented <= 3 spaces).
  const lines = source.split(/\r?\n/);
  const out: string[] = [];
  let plainBuf: string[] = [];
  let fenceChar: string | null = null;
  let fenceLen = 0;

  const flushPlain = () => {
    if (plainBuf.length === 0) return;
    out.push(processOutsideInlineCode(plainBuf.join("\n"), options));
    plainBuf = [];
  };

  for (const line of lines) {
    if (fenceChar === null) {
      const m = /^ {0,3}(`{3,}|~{3,})/.exec(line);
      if (m) {
        flushPlain();
        fenceChar = m[1]![0]!;
        fenceLen = m[1]!.length;
        out.push(line);
        continue;
      }
      plainBuf.push(line);
    } else {
      out.push(line);
      const closeRe = new RegExp(`^ {0,3}${fenceChar}{${fenceLen},}[ \\t]*$`);
      if (closeRe.test(line)) {
        fenceChar = null;
        fenceLen = 0;
      }
    }
  }
  flushPlain();

  return out.join("\n");
}

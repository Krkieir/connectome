import { Children, isValidElement, memo, useEffect, useId, useMemo, useRef, useState } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import rehypeHighlight from "rehype-highlight";
import rehypeKatex from "rehype-katex";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Code2,
  Copy,
  Download,
  Eye,
  FileCode2,
  Flame,
  Info,
  Lightbulb,
  MessageSquare,
} from "lucide-react";
import {
  extractCitationLinkTooltip,
  isCitationLinkTitle,
  normalizeMarkdownForDisplay,
  safeUrlTransform,
  type SourceCitation,
} from "../utils/markdown";
import { createTranslator, plural, useI18n, useTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";

const tStatic = createTranslator(chatDict);

type MermaidApi = typeof import("mermaid").default;

let mermaidPromise: Promise<MermaidApi> | null = null;

function loadMermaid(): Promise<MermaidApi> {
  if (!mermaidPromise) {
    mermaidPromise = import("mermaid").then((mod) => {
      const api = mod.default;
      api.initialize({
        startOnLoad: false,
        theme: "dark",
        securityLevel: "strict",
      });
      return api;
    });
  }
  return mermaidPromise;
}

const REMARK_GFM = [remarkGfm];
const REMARK_GFM_MATH = [remarkGfm, remarkMath];

type RehypeHighlightEntry = [typeof rehypeHighlight, { ignoreMissing: boolean }];
const REHYPE_HL: RehypeHighlightEntry = [rehypeHighlight, { ignoreMissing: true }];

const REHYPE_NONE: never[] = [];
const REHYPE_BR = [rehypeTableBr];
const REHYPE_KATEX = [rehypeKatex];
const REHYPE_HL_ONLY = [REHYPE_HL];
const REHYPE_BR_KATEX = [rehypeTableBr, rehypeKatex];
const REHYPE_BR_HL = [rehypeTableBr, REHYPE_HL];
const REHYPE_KATEX_HL = [rehypeKatex, REHYPE_HL];
const REHYPE_ALL = [rehypeTableBr, rehypeKatex, REHYPE_HL];

const BR_RE_FAST = /<br\s*\/?>/i;

interface HastNode {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: HastNode[];
}

const BR_RE = /<br\s*\/?>/i;
const BR_SPLIT_RE = /(<br\s*\/?>)/gi;

/**
 * Safely converts literal `<br>` / `<br/>` tags inside table cells (without enabling raw HTML).
 */
function rehypeTableBr() {
  const transformChildren = (node: HastNode, inCell: boolean) => {
    if (!Array.isArray(node.children)) return;
    const nextInCell = inCell || node.tagName === "td" || node.tagName === "th";
    const nextChildren: HastNode[] = [];
    for (const child of node.children) {
      if (
        nextInCell &&
        (child.type === "text" || child.type === "raw") &&
        typeof child.value === "string" &&
        BR_RE.test(child.value)
      ) {
        const parts = child.value.split(BR_SPLIT_RE);
        for (const part of parts) {
          if (!part) continue;
          if (BR_RE.test(part)) {
            nextChildren.push({ type: "element", tagName: "br", properties: {}, children: [] });
          } else {
            nextChildren.push({ type: "text", value: part });
          }
        }
        continue;
      }
      if (child.type === "element" && child.tagName !== "code" && child.tagName !== "pre") {
        transformChildren(child, nextInCell);
      }
      nextChildren.push(child);
    }
    node.children = nextChildren;
  };
  return (tree: HastNode) => {
    transformChildren(tree, false);
  };
}

function MermaidBlock({ code }: { code: string }) {
  const t = useTranslator(chatDict);
  const id = useId().replace(/:/g, "_");
  const [svg, setSvg] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    loadMermaid()
      .then((api) => api.render(`mermaid_${id}`, code))
      .then((res) => {
        if (!cancelled) {
          setSvg(res.svg);
          setError(null);
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : String(err));
        }
      });
    return () => {
      cancelled = true;
    };
  }, [code, id]);

  if (error) {
    return (
      <pre className="code-block">
        <code>{code}</code>
      </pre>
    );
  }

  if (!svg) {
    return <div className="mermaid-loading">{t("mermaidRendering")}</div>;
  }

  return (
    <div
      className="mermaid-container"
      dangerouslySetInnerHTML={{ __html: svg }}
    />
  );
}

function CarouselBlock({
  raw,
  provider,
  onOpenChat,
}: {
  raw: string;
  provider?: string;
  onOpenChat?: (chatId: string) => void;
}) {
  const t = useTranslator(chatDict);
  const slides = useMemo(
    () =>
      raw
        .split(/<!--\s*slide\s*-->/i)
        .map((s) => s.trim())
        .filter((s) => s.length > 0),
    [raw],
  );
  const [idx, setIdx] = useState(0);
  if (slides.length === 0) return null;
  const safeIdx = Math.min(idx, slides.length - 1);

  return (
    <div className="md-carousel">
      <div className="md-carousel-stage">
        <MarkdownView
          content={slides[safeIdx]!}
          provider={provider}
          onOpenChat={onOpenChat}
        />
      </div>
      {slides.length > 1 && (
        <div className="md-carousel-nav">
          <button
            type="button"
            className="gem-icon-btn-xs"
            onClick={() => setIdx((safeIdx - 1 + slides.length) % slides.length)}
            title={t("carouselPrev")}
          >
            <ChevronLeft size={14} />
          </button>
          <span>
            {safeIdx + 1} / {slides.length}
          </span>
          <button
            type="button"
            className="gem-icon-btn-xs"
            onClick={() => setIdx((safeIdx + 1) % slides.length)}
            title={t("carouselNext")}
          >
            <ChevronRight size={14} />
          </button>
        </div>
      )}
    </div>
  );
}

const ALERT_META: Record<
  string,
  { labelKey: "alertNote" | "alertTip" | "alertImportant" | "alertWarning" | "alertCaution"; Icon: typeof Info }
> = {
  NOTE: { labelKey: "alertNote", Icon: Info },
  TIP: { labelKey: "alertTip", Icon: Lightbulb },
  IMPORTANT: { labelKey: "alertImportant", Icon: Info },
  WARNING: { labelKey: "alertWarning", Icon: AlertTriangle },
  CAUTION: { labelKey: "alertCaution", Icon: Flame },
};

function parseGithubAlert(children: React.ReactNode): {
  kind: string;
  body: React.ReactNode;
} | null {
  const arr = Children.toArray(children).filter(
    (c) => isValidElement(c) || (typeof c === "string" && c.trim().length > 0),
  );
  if (arr.length === 0) return null;
  const first = arr[0];
  if (!isValidElement(first) || first.type !== "p") return null;
  const pProps = first.props as { children?: React.ReactNode };
  const pChildren = Children.toArray(pProps.children);
  const firstText = pChildren[0];
  if (typeof firstText !== "string") return null;
  const m = /^\s*\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\][ \t]*\r?\n?([\s\S]*)$/i.exec(
    firstText,
  );
  if (!m) return null;
  const kind = m[1]!.toUpperCase();
  const restFirst = m[2] ?? "";
  const rebuiltFirstChildren = [
    ...(restFirst ? [restFirst] : []),
    ...pChildren.slice(1),
  ];
  const restBlocks = arr.slice(1);
  const body = (
    <>
      {rebuiltFirstChildren.length > 0 && <p>{rebuiltFirstChildren}</p>}
      {restBlocks}
    </>
  );
  return { kind, body };
}

function extractPlainText(node: React.ReactNode): string {
  if (node == null || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(extractPlainText).join("");
  if (isValidElement(node)) {
    const props = node.props as { children?: React.ReactNode };
    return extractPlainText(props.children);
  }
  return "";
}

function CodeBlock({
  className,
  children,
  provider,
  onOpenChat,
}: {
  className?: string;
  children: React.ReactNode;
  provider?: string;
  onOpenChat?: (chatId: string) => void;
}) {
  const t = useTranslator(chatDict);
  const [copied, setCopied] = useState(false);
  const [showPreview, setShowPreview] = useState(false);
  const rawText = extractPlainText(children).replace(/\n$/, "");
  const langMatch = /language-([^\s]+)/.exec(className ?? "");
  const lang = langMatch?.[1]?.toLowerCase() ?? "";

  if (lang === "mermaid") {
    return <MermaidBlock code={rawText} />;
  }
  if (lang === "carousel") {
    return <CarouselBlock raw={rawText} provider={provider} onOpenChat={onOpenChat} />;
  }

  const canPreview =
    (lang === "html" || lang === "htm" || lang === "svg") && rawText.trim().length > 0;
  const previewSrcDoc =
    lang === "svg"
      ? `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:;"><style>body{margin:0;padding:12px;display:flex;justify-content:center;align-items:center;min-height:100vh;box-sizing:border-box;background:#ffffff;}</style></head><body>${rawText}</body></html>`
      : `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:;"></head><body>${rawText}</body></html>`;

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(rawText);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // Ignore clipboard permission errors
    }
  };

  return (
    <div className="code-wrapper">
      <div className="code-header">
        <span className="code-lang">{lang || "text"}</span>
        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
          {canPreview && (
            <button
              type="button"
              className="icon-btn-sm"
              onClick={() => setShowPreview((v) => !v)}
              title={showPreview ? t("previewCode") : t("previewRender")}
            >
              {showPreview ? <Code2 size={14} /> : <Eye size={14} />}
              <span>{showPreview ? t("previewCode") : t("previewRender")}</span>
            </button>
          )}
          <button
            type="button"
            className="icon-btn-sm"
            onClick={handleCopy}
            title={t("copyCodeTitle")}
          >
            {copied ? <Check size={14} /> : <Copy size={14} />}
            <span>{copied ? t("copied") : t("copy")}</span>
          </button>
        </div>
      </div>
      {showPreview && canPreview ? (
        <iframe
          className="code-safe-preview-frame"
          sandbox=""
          referrerPolicy="no-referrer"
          title={`${lang.toUpperCase()} preview`}
          srcDoc={previewSrcDoc}
        />
      ) : (
        <pre className="code-block">
          <code className={className}>{children}</code>
        </pre>
      )}
    </div>
  );
}

function GemTable({ children }: { children: React.ReactNode }) {
  const t = useTranslator(chatDict);
  const tableRef = useRef<HTMLTableElement>(null);
  const [copiedMode, setCopiedMode] = useState<"tsv" | "md" | null>(null);

  const readMatrix = (): string[][] => {
    const el = tableRef.current;
    if (!el) return [];
    return Array.from(el.querySelectorAll("tr")).map((tr) =>
      Array.from(tr.querySelectorAll("th, td")).map((cell) =>
        (cell.textContent ?? "").replace(/\s+/g, " ").trim(),
      ),
    );
  };

  const handleCopyTable = async () => {
    const rows = readMatrix().map((r) => r.join("\t"));
    if (rows.length === 0) return;
    try {
      await navigator.clipboard.writeText(rows.join("\n"));
      setCopiedMode("tsv");
      setTimeout(() => setCopiedMode(null), 1500);
    } catch {
      // Ignore clipboard failures
    }
  };

  const handleCopyMarkdown = async () => {
    const matrix = readMatrix();
    if (matrix.length === 0) return;
    const esc = (s: string) => s.replace(/\|/g, "\\|");
    const header = `| ${matrix[0]!.map(esc).join(" | ")} |`;
    const sep = `| ${matrix[0]!.map(() => "---").join(" | ")} |`;
    const body = matrix.slice(1).map((r) => `| ${r.map(esc).join(" | ")} |`);
    try {
      await navigator.clipboard.writeText([header, sep, ...body].join("\n"));
      setCopiedMode("md");
      setTimeout(() => setCopiedMode(null), 1500);
    } catch {
      // Ignore clipboard failures
    }
  };

  const handleDownloadCsv = () => {
    const matrix = readMatrix();
    if (matrix.length === 0) return;
    const escCsv = (s: string) =>
      /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
    const csv = matrix.map((r) => r.map(escCsv).join(",")).join("\r\n");
    const blob = new Blob([`\uFEFF${csv}`], { type: "text/csv;charset=utf-8;" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "table.csv";
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="gem-table-card">
      <div className="gem-table-wrap">
        <table ref={tableRef}>{children}</table>
      </div>
      <div className="gem-table-footer">
        <button
          type="button"
          className="gem-table-copy-btn"
          onClick={handleCopyTable}
          title={t("copyTableTsv")}
        >
          {copiedMode === "tsv" ? <Check size={13} /> : <Copy size={13} />}
          <span>{copiedMode === "tsv" ? t("copied") : t("copy")}</span>
        </button>
        <button
          type="button"
          className="gem-table-copy-btn"
          onClick={handleCopyMarkdown}
          title={t("copyTableMd")}
        >
          {copiedMode === "md" ? <Check size={13} /> : <FileCode2 size={13} />}
          <span>{copiedMode === "md" ? t("markdownCopied") : "Markdown"}</span>
        </button>
        <button
          type="button"
          className="gem-table-copy-btn"
          onClick={handleDownloadCsv}
          title={t("downloadCsv")}
        >
          <Download size={13} />
          <span>CSV</span>
        </button>
      </div>
    </div>
  );
}

function CollapsibleList({
  ordered,
  start,
  className,
  children,
}: {
  ordered: boolean;
  start?: number;
  className?: string;
  children: React.ReactNode;
}) {
  const t = useTranslator(chatDict);
  const [expanded, setExpanded] = useState(false);
  const items = Children.toArray(children).filter(
    (child) => isValidElement(child) || (typeof child === "string" && child.trim().length > 0),
  );
  const shouldCollapse = items.length > 8;
  const shown = shouldCollapse && !expanded ? items.slice(0, 6) : items;
  const hiddenCount = items.length - 6;

  return (
    <div className="gem-list-wrap">
      {ordered ? (
        <ol start={start} className={className}>
          {shown}
        </ol>
      ) : (
        <ul className={className}>{shown}</ul>
      )}
      {shouldCollapse && (
        <button
          type="button"
          className="gem-list-expand-btn"
          onClick={() => setExpanded((v) => !v)}
        >
          <ChevronDown
            size={14}
            className={`gem-thinking-chevron ${expanded ? "open" : ""}`}
          />
          <span>
            {expanded
              ? t("collapseList")
              : t("showMoreItems", {
                  count: hiddenCount,
                  unit: plural(hiddenCount, ["пункт", "пункта", "пунктов"], ["item", "items"]),
                })}
          </span>
        </button>
      )}
    </div>
  );
}

function FileLink({ href, children }: { href: string; children: React.ReactNode }) {
  const t = useTranslator(chatDict);
  const [copied, setCopied] = useState(false);
  const decoded = useMemo(() => {
    try {
      return decodeURIComponent(href.replace(/^file:\/\/\//i, ""));
    } catch {
      return href.replace(/^file:\/\/\//i, "");
    }
  }, [href]);

  const handleClick = async (e: React.MouseEvent) => {
    e.preventDefault();
    try {
      await navigator.clipboard.writeText(decoded);
      setCopied(true);
      setTimeout(() => setCopied(false), 1200);
    } catch {
      // Ignore clipboard failures
    }
  };

  return (
    <a
      href={href}
      onClick={handleClick}
      className="md-file-link"
      title={copied ? t("pathCopied") : decoded}
    >
      <FileCode2 size={12} />
      <span>{children}</span>
    </a>
  );
}

export const MarkdownView = memo(function MarkdownView({
  content,
  provider,
  citations,
  stripTrailingSourcesBlock,
  onOpenChat,
  renderCitationGroup,
}: {
  content: string;
  provider?: string;
  citations?: SourceCitation[];
  stripTrailingSourcesBlock?: boolean;
  onOpenChat?: (chatId: string) => void;
  renderCitationGroup?: (indices: number[], groupKey: string) => React.ReactNode;
}) {
  const { locale } = useI18n();
  const normalized = useMemo(
    () =>
      normalizeMarkdownForDisplay(content, {
        provider,
        citations,
        stripTrailingSourcesBlock,
      }),
    [content, provider, citations, stripTrailingSourcesBlock],
  );

  const components = useMemo<Components>(
    () => ({
      pre({ children }) {
        const childArr = Children.toArray(children);
        const first = childArr[0];
        if (isValidElement(first)) {
          const props = first.props as { className?: string; children?: React.ReactNode };
          return (
            <CodeBlock
              className={props.className}
              provider={provider}
              onOpenChat={onOpenChat}
            >
              {props.children}
            </CodeBlock>
          );
        }
        return (
          <CodeBlock provider={provider} onOpenChat={onOpenChat}>
            {children}
          </CodeBlock>
        );
      },
      blockquote({ children }) {
        const alert = parseGithubAlert(children);
        if (alert) {
          const meta = ALERT_META[alert.kind] ?? ALERT_META.NOTE!;
          const Icon = meta.Icon;
          return (
            <div className={`md-alert md-alert-${alert.kind.toLowerCase()}`}>
              <div className="md-alert-title">
                <Icon size={14} />
                <span>{tStatic(meta.labelKey)}</span>
              </div>
              <div className="md-alert-body">{alert.body}</div>
            </div>
          );
        }
        return <blockquote>{children}</blockquote>;
      },
      table({ children }) {
        return <GemTable>{children}</GemTable>;
      },
      ul({ className, children }) {
        return (
          <CollapsibleList ordered={false} className={className}>
            {children}
          </CollapsibleList>
        );
      },
      ol({ start, className, children }) {
        return (
          <CollapsibleList ordered start={start} className={className}>
            {children}
          </CollapsibleList>
        );
      },
      a({ href, title, children }) {
        if (href && /^file:\/\//i.test(href)) {
          return <FileLink href={href}>{children}</FileLink>;
        }
        if (href && /^conversation:\/\//i.test(href) && onOpenChat) {
          const convId = href.replace(/^conversation:\/\//i, "").trim();
          return (
            <a
              href={href}
              className="md-file-link"
              onClick={(e) => {
                e.preventDefault();
                onOpenChat(convId.startsWith("antigravity_") ? convId : `antigravity_${convId}`);
              }}
              title={tStatic("openConversation", { id: convId })}
            >
              <MessageSquare size={12} />
              <span>{children}</span>
            </a>
          );
        }
        if (title && title.startsWith("connectome-cite-group:") && renderCitationGroup) {
          const raw = title.slice("connectome-cite-group:".length).trim();
          const [keyPart, idxPart = ""] = raw.split("|");
          const indices = idxPart
            .split(",")
            .map((s) => Number.parseInt(s.trim(), 10))
            .filter((n) => Number.isFinite(n) && n > 0);
          if (indices.length > 0) {
            return <>{renderCitationGroup(indices, keyPart || idxPart)}</>;
          }
        }
        if (isCitationLinkTitle(title)) {
          const tip = extractCitationLinkTooltip(title);
          return (
            <a
              href={href}
              target="_blank"
              rel="noopener noreferrer"
              className="md-cite-badge"
              title={tip}
            >
              {children}
            </a>
          );
        }
        return (
          <a
            href={href}
            target="_blank"
            rel="noopener noreferrer"
            title={title}
          >
            {children}
          </a>
        );
      },
      code({ className, children, ...props }) {
        return (
          <code className={className ? `${className} inline-code` : "inline-code"} {...props}>
            {children}
          </code>
        );
      },
    }),
    [provider, onOpenChat, renderCitationGroup, locale],
  );

  const remarkPlugins = useMemo(
    () =>
      normalized.includes("$") || normalized.includes("\\(") || normalized.includes("\\[")
        ? REMARK_GFM_MATH
        : REMARK_GFM,
    [normalized],
  );
  const rehypePlugins = useMemo(() => {
    const hasBr = normalized.includes("|") && BR_RE_FAST.test(normalized);
    const hasMath = remarkPlugins === REMARK_GFM_MATH;
    const hasCode = normalized.includes("```") || normalized.includes("~~~");
    if (hasBr && hasMath && hasCode) return REHYPE_ALL;
    if (hasBr && hasMath) return REHYPE_BR_KATEX;
    if (hasBr && hasCode) return REHYPE_BR_HL;
    if (hasMath && hasCode) return REHYPE_KATEX_HL;
    if (hasBr) return REHYPE_BR;
    if (hasMath) return REHYPE_KATEX;
    if (hasCode) return REHYPE_HL_ONLY;
    return REHYPE_NONE;
  }, [normalized, remarkPlugins]);

  return (
    <div className="markdown-body">
      <ReactMarkdown
        remarkPlugins={remarkPlugins}
        rehypePlugins={rehypePlugins}
        urlTransform={safeUrlTransform}
        components={components}
      >
        {normalized}
      </ReactMarkdown>
    </div>
  );
});

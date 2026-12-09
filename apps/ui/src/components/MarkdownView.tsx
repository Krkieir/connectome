import { Children, isValidElement, useEffect, useId, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import rehypeHighlight from "rehype-highlight";
import rehypeKatex from "rehype-katex";
import mermaid from "mermaid";
import { Check, ChevronDown, Copy } from "lucide-react";

let mermaidInitialized = false;

function ensureMermaidInit() {
  if (!mermaidInitialized) {
    mermaid.initialize({
      startOnLoad: false,
      theme: "dark",
      securityLevel: "strict",
    });
    mermaidInitialized = true;
  }
}

function MermaidBlock({ code }: { code: string }) {
  const id = useId().replace(/:/g, "_");
  const [svg, setSvg] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    ensureMermaidInit();
    mermaid
      .render(`mermaid_${id}`, code)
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
    return <div className="mermaid-loading">Рендеринг диаграммы...</div>;
  }

  return (
    <div
      className="mermaid-container"
      dangerouslySetInnerHTML={{ __html: svg }}
    />
  );
}

function CodeBlock({
  className,
  children,
}: {
  className?: string;
  children: React.ReactNode;
}) {
  const [copied, setCopied] = useState(false);
  const rawText = String(children).replace(/\n$/, "");
  const langMatch = /language-([^\s]+)/.exec(className ?? "");
  const lang = langMatch?.[1]?.toLowerCase() ?? "";

  if (lang === "mermaid") {
    return <MermaidBlock code={rawText} />;
  }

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
        <button
          type="button"
          className="icon-btn-sm"
          onClick={handleCopy}
          title="Копировать код"
        >
          {copied ? <Check size={14} /> : <Copy size={14} />}
          <span>{copied ? "Скопировано" : "Копировать"}</span>
        </button>
      </div>
      <pre className="code-block">
        <code className={className}>{children}</code>
      </pre>
    </div>
  );
}

function GemTable({ children }: { children: React.ReactNode }) {
  const tableRef = useRef<HTMLTableElement>(null);
  const [copied, setCopied] = useState(false);

  const handleCopyTable = async () => {
    const el = tableRef.current;
    if (!el) return;
    const rows = Array.from(el.querySelectorAll("tr")).map((tr) =>
      Array.from(tr.querySelectorAll("th, td"))
        .map((cell) => (cell.textContent ?? "").replace(/\s+/g, " ").trim())
        .join("\t"),
    );
    try {
      await navigator.clipboard.writeText(rows.join("\n"));
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // Ignore clipboard failures
    }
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
          title="Копировать таблицу"
        >
          {copied ? <Check size={13} /> : <Copy size={13} />}
          <span>{copied ? "Скопировано" : "Копировать таблицу"}</span>
        </button>
      </div>
    </div>
  );
}

function CollapsibleList({
  ordered,
  children,
}: {
  ordered: boolean;
  children: React.ReactNode;
}) {
  const [expanded, setExpanded] = useState(false);
  const items = Children.toArray(children).filter(
    (child) => isValidElement(child) || (typeof child === "string" && child.trim().length > 0),
  );
  const shouldCollapse = items.length > 8;
  const shown = shouldCollapse && !expanded ? items.slice(0, 6) : items;
  const hiddenCount = items.length - 6;

  return (
    <div className="gem-list-wrap">
      {ordered ? <ol>{shown}</ol> : <ul>{shown}</ul>}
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
              ? "Свернуть список"
              : `Показать ещё ${hiddenCount} ${hiddenCount === 1 ? "пункт" : hiddenCount < 5 ? "пункта" : "пунктов"}`}
          </span>
        </button>
      )}
    </div>
  );
}

export function MarkdownView({ content }: { content: string }) {
  return (
    <div className="markdown-body">
      <ReactMarkdown
        remarkPlugins={[remarkGfm, remarkMath]}
        rehypePlugins={[rehypeKatex, rehypeHighlight]}
        components={{
          pre({ children }) {
            return <>{children}</>;
          },
          table({ children }) {
            return <GemTable>{children}</GemTable>;
          },
          ul({ children }) {
            return <CollapsibleList ordered={false}>{children}</CollapsibleList>;
          },
          ol({ children }) {
            return <CollapsibleList ordered>{children}</CollapsibleList>;
          },
          code({ className, children, ...props }) {
            const isBlock = Boolean(className) || String(children).includes("\n");
            if (!isBlock) {
              return (
                <code className="inline-code" {...props}>
                  {children}
                </code>
              );
            }
            return <CodeBlock className={className}>{children}</CodeBlock>;
          },
        }}
      >
        {content}
      </ReactMarkdown>
    </div>
  );
}

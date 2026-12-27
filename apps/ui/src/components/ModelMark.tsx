import { Terminal } from "lucide-react";

type MarkKind =
  | "gemini"
  | "claude"
  | "openai"
  | "deepseek"
  | "perplexity"
  | "grok"
  | "mistral"
  | "llama"
  | "qwen"
  | "cli"
  | "connectome";

function detectFromText(s: string): MarkKind | null {
  if (/gemini|gemma|helium|hydrogen|bard|\bgoogle\b/.test(s)) return "gemini";
  if (/claude|anthropic|sonnet|opus|haiku/.test(s)) return "claude";
  if (/openai|chatgpt|codex|\bgpt\b|^o[134](-|$|\b)/.test(s)) return "openai";
  if (/deepseek/.test(s)) return "deepseek";
  if (/perplexity|sonar/.test(s)) return "perplexity";
  if (/\bgrok\b|\bxai\b|x-ai/.test(s)) return "grok";
  if (/mistral|mixtral|codestral|devstral/.test(s)) return "mistral";
  if (/llama|\bmeta\b/.test(s)) return "llama";
  if (/qwen|qwq/.test(s)) return "qwen";
  return null;
}

function detectMark(model?: string | null, provider?: string | null, isCli = false): MarkKind {
  const fromModel = model ? detectFromText(model.toLowerCase()) : null;
  if (fromModel) return fromModel;
  const fromProvider = provider ? detectFromText(provider.toLowerCase()) : null;
  if (fromProvider) return fromProvider;
  return isCli ? "cli" : "connectome";
}

export function shortModelLabel(model: string, provider?: string | null): string {
  const trimmed = model.trim();
  if (!trimmed) return model;

  let name = trimmed.includes("/") ? trimmed.slice(trimmed.lastIndexOf("/") + 1).trim() : trimmed;

  if (provider) {
    const pEsc = provider.trim().replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    if (pEsc) {
      const m = name.match(new RegExp(`^${pEsc}[\\s\\-_:]+(.+)$`, "i"));
      if (m && m[1].trim().length >= 2) {
        name = m[1].trim();
      }
    }
  }

  const stripped = name
    .replace(
      /^(?:gemini|gemma|google|claude|anthropic|openai|chatgpt|deepseek|perplexity|mistral|meta|llama|qwen|grok|xai|x-ai)[\s\-_:]+/i,
      "",
    )
    .trim();
  if (stripped && stripped.length >= 2) {
    name = stripped;
  }

  return name || trimmed;
}

interface ModelMarkProps {
  model?: string | null;
  provider?: string | null;
  isCli?: boolean;
  size?: number;
  className?: string;
}

/** Monochrome inline SVG thumbnail matching the active model or provider family. */
export function ModelMark({
  model,
  provider,
  isCli = false,
  size = 14,
  className,
}: ModelMarkProps) {
  const kind = detectMark(model, provider, isCli);

  if (kind === "cli") {
    return <Terminal size={size} className={className} aria-hidden="true" />;
  }

  const base = {
    width: size,
    height: size,
    viewBox: "0 0 24 24",
    className,
    "aria-hidden": true as const,
  };

  switch (kind) {
    case "gemini":
      return (
        <svg {...base} fill="currentColor">
          <path d="M12 2c.6 5.2 4.8 9.4 10 10-5.2.6-9.4 4.8-10 10-.6-5.2-4.8-9.4-10-10 5.2-.6 9.4-4.8 10-10Z" />
        </svg>
      );

    case "claude":
      return (
        <svg {...base} fill="none" stroke="currentColor" strokeWidth={2.2} strokeLinecap="round">
          <path d="M12 3v6M12 15v6M4.2 7.5l5.2 3M14.6 13.5l5.2 3M19.8 7.5l-5.2 3M9.4 13.5l-5.2 3" />
        </svg>
      );

    case "openai":
      return (
        <svg {...base} fill="none" stroke="currentColor" strokeWidth={1.9} strokeLinejoin="round">
          <circle cx="12" cy="12" r="3" />
          <path d="M12 3.5 19.3 7.7v8.6L12 20.5 4.7 16.3V7.7L12 3.5Z" />
          <path d="M12 3.5v5.5M19.3 7.7l-4.7 2.8M19.3 16.3l-4.7-2.8M12 20.5V15M4.7 16.3l4.7-2.8M4.7 7.7l4.7 2.8" />
        </svg>
      );

    case "deepseek":
      return (
        <svg {...base} fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round">
          <path d="M3 13c2.5-4.5 7.5-7 13-5.5 2 .6 3.6 1.8 5 3.5-2 .6-3.4 1.8-4.5 3.6-2 3.2-5.4 4.4-8.8 3.6C5 17.6 3.4 15.6 3 13Z" />
          <circle cx="14.5" cy="11.2" r="1" fill="currentColor" stroke="none" />
        </svg>
      );

    case "perplexity":
      return (
        <svg {...base} fill="none" stroke="currentColor" strokeWidth={1.9} strokeLinecap="round" strokeLinejoin="round">
          <path d="M12 3v18M6.5 4.5 12 9.5l5.5-5M5 9.5h14v7.5l-7 3.5-7-3.5V9.5Z" />
        </svg>
      );

    case "grok":
      return (
        <svg {...base} fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round">
          <circle cx="12" cy="12" r="8" />
          <path d="M6.5 17.5 18 6" />
        </svg>
      );

    case "mistral":
      return (
        <svg {...base} fill="currentColor">
          <rect x="3" y="4" width="4" height="4" rx="0.8" />
          <rect x="17" y="4" width="4" height="4" rx="0.8" />
          <rect x="3" y="10" width="8" height="4" rx="0.8" />
          <rect x="13" y="10" width="8" height="4" rx="0.8" />
          <rect x="3" y="16" width="18" height="4" rx="0.8" />
        </svg>
      );

    case "llama":
      return (
        <svg {...base} fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round">
          <path d="M3.5 15c0-3.2 2.1-6 4.4-6 2.1 0 3.1 2.2 4.1 3.6 1-1.4 2-3.6 4.1-3.6 2.3 0 4.4 2.8 4.4 6 0 2.1-1.3 3.5-3.1 3.5-2.1 0-3.3-2-5.4-5.2-2.1 3.2-3.3 5.2-5.4 5.2-1.8 0-3.1-1.4-3.1-3.5Z" />
        </svg>
      );

    case "qwen":
      return (
        <svg {...base} fill="none" stroke="currentColor" strokeWidth={1.9} strokeLinejoin="round">
          <path d="M12 3 20 7.6v8.8L12 21l-8-4.6V7.6L12 3Z" />
          <path d="M12 7.5 16.5 10v4L12 16.5 7.5 14v-4L12 7.5Z" />
        </svg>
      );

    case "connectome":
    default:
      return (
        <svg {...base} fill="none" stroke="currentColor" strokeWidth={1.9}>
          <circle cx="12" cy="5.5" r="2.2" />
          <circle cx="6.2" cy="16.5" r="2.2" />
          <circle cx="17.8" cy="16.5" r="2.2" />
          <path d="M10.9 7.4 7.3 14.6M13.1 7.4l3.6 7.2M8.4 16.5h7.2" strokeLinecap="round" />
        </svg>
      );
  }
}

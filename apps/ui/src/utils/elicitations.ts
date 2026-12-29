import type { AttachmentRef } from "../api/types";
import { createTranslator } from "../i18n";
import { coreDict } from "../i18n/locales/core";

const tCore = createTranslator(coreDict);

export interface ElicitationItem {
  label: string;
  query: string;
}

export interface ElicitationGroup {
  message: string | null;
  items: ElicitationItem[];
}

export interface StepItem {
  title: string;
  subtitle: string | null;
  bodyMd: string;
}

export interface TimelineEventItem {
  time: string | null;
  title: string;
  bodyMd: string;
}

export interface CalloutItem {
  title: string | null;
  kind: string;
  bodyMd: string;
}

export interface ChecklistItem {
  id: string;
  label: string;
  sublines: string[];
  category: string;
  checked: boolean;
}

export interface ChecklistBlock {
  title: string;
  categories: string[];
  items: ChecklistItem[];
}

export interface InlineImageBlock {
  url: string;
  alt: string;
  caption: string | null;
  kind: "generated" | "search";
}

export interface MiniAppFallbackBlock {
  title: string;
  templateName: string;
}

export type ContentSegment =
  | { type: "markdown"; content: string }
  | { type: "steps"; items: StepItem[] }
  | { type: "timeline"; items: TimelineEventItem[] }
  | { type: "callout"; item: CalloutItem }
  | { type: "checklist"; data: ChecklistBlock }
  | { type: "mini_app_fallback"; data: MiniAppFallbackBlock }
  | { type: "image"; image: InlineImageBlock };

function decodeHtmlEntities(input: string): string {
  return input
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&#39;/g, "'")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");
}

function readAttr(attrs: string, name: string): string | null {
  const re = new RegExp(`${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, "i");
  const m = re.exec(attrs);
  if (!m) return null;
  return decodeHtmlEntities((m[1] ?? m[2] ?? "").trim());
}

function parseStepsBlock(inner: string): StepItem[] {
  const items: StepItem[] = [];
  const stepRe = /<Step\b([^>]*)>([\s\S]*?)<\/Step>/gi;
  let m: RegExpExecArray | null;
  while ((m = stepRe.exec(inner)) !== null) {
    const title = readAttr(m[1], "title") ?? tCore("stepFallback", { n: items.length + 1 });
    const subtitle = readAttr(m[1], "subtitle");
    const bodyMd = m[2].trim();
    items.push({ title, subtitle, bodyMd });
  }
  return items;
}

function parseTimelineBlock(inner: string): TimelineEventItem[] {
  const items: TimelineEventItem[] = [];
  const evRe = /<TimelineEvent\b([^>]*)>([\s\S]*?)<\/TimelineEvent>/gi;
  let m: RegExpExecArray | null;
  while ((m = evRe.exec(inner)) !== null) {
    const title = readAttr(m[1], "title") ?? "";
    const time = readAttr(m[1], "time");
    const bodyMd = m[2].trim();
    items.push({ time, title, bodyMd });
  }
  return items;
}

/**
 * Splits Markdown into plain vs fenced-code segments so Gemini custom tag extraction
 * never mutates code examples inside ``` or ~~~ blocks.
 */
function protectFencedCode(source: string): { masked: string; blocks: string[] } {
  const blocks: string[] = [];
  const lines = source.split(/\r?\n/);
  const out: string[] = [];
  let fenceChar: string | null = null;
  let fenceLen = 0;
  let buf: string[] = [];

  for (const line of lines) {
    if (fenceChar === null) {
      const m = /^ {0,3}(`{3,}|~{3,})/.exec(line);
      if (m) {
        fenceChar = m[1]![0]!;
        fenceLen = m[1]!.length;
        buf = [line];
        continue;
      }
      out.push(line);
    } else {
      buf.push(line);
      const closeRe = new RegExp(`^ {0,3}${fenceChar}{${fenceLen},}[ \\t]*$`);
      if (closeRe.test(line)) {
        const idx = blocks.length;
        blocks.push(buf.join("\n"));
        out.push(`\u0000CODE_BLOCK_${idx}\u0000`);
        fenceChar = null;
        fenceLen = 0;
        buf = [];
      }
    }
  }
  if (buf.length > 0) {
    const idx = blocks.length;
    blocks.push(buf.join("\n"));
    out.push(`\u0000CODE_BLOCK_${idx}\u0000`);
  }
  return { masked: out.join("\n"), blocks };
}

function restoreFencedCode(text: string, blocks: string[]): string {
  if (blocks.length === 0) return text;
  return text.replace(/\u0000CODE_BLOCK_(\d+)\u0000/g, (_m, idxStr: string) => {
    const idx = Number.parseInt(idxStr, 10);
    return blocks[idx] ?? "";
  });
}

function protectInlineCode(source: string): { masked: string; spans: string[] } {
  const spans: string[] = [];
  let out = "";
  let i = 0;
  while (i < source.length) {
    if (source[i] === "`") {
      let runEnd = i;
      while (runEnd < source.length && source[runEnd] === "`") runEnd++;
      const tickCount = runEnd - i;
      const needle = "`".repeat(tickCount);
      let search = runEnd;
      let closeIdx = -1;
      while (search < source.length) {
        const found = source.indexOf(needle, search);
        if (found === -1) break;
        const beforeOk = found === 0 || source[found - 1] !== "`";
        const afterEnd = found + tickCount;
        const afterOk = afterEnd >= source.length || source[afterEnd] !== "`";
        if (beforeOk && afterOk) {
          closeIdx = found;
          break;
        }
        search = found;
        while (search < source.length && source[search] === "`") search++;
      }
      if (closeIdx !== -1) {
        const idx = spans.length;
        spans.push(source.slice(i, closeIdx + tickCount));
        out += `\u0000INLINE_CODE_${idx}\u0000`;
        i = closeIdx + tickCount;
        continue;
      }
      out += source.slice(i, runEnd);
      i = runEnd;
      continue;
    }
    out += source[i];
    i++;
  }
  return { masked: out, spans };
}

function restoreInlineCode(text: string, spans: string[]): string {
  if (spans.length === 0) return text;
  return text.replace(/\u0000INLINE_CODE_(\d+)\u0000/g, (_m, idxStr: string) => {
    const idx = Number.parseInt(idxStr, 10);
    return spans[idx] ?? "";
  });
}

/**
 * Extracts Gemini custom UI tags (`<ElicitationsGroup>`, `<FollowUp>`, `<Steps>`,
 * `<Timeline>`, `<Callout>`, `<Expansion>`, `<Image>`) and strips internal placeholder URLs.
 * Never mutates fenced or inline code blocks.
 */
export function extractElicitations(
  contentMd: string,
  attachments: AttachmentRef[] = [],
  resolveMediaUrl?: (relativePath: string) => string,
): {
  cleanedMd: string;
  segments: ContentSegment[];
  groups: ElicitationGroup[];
  inlineAttachmentIds: string[];
} {
  const groups: ElicitationGroup[] = [];
  const inlineAttachmentIds: string[] = [];

  const { masked: noFences, blocks } = protectFencedCode(contentMd);
  const { masked, spans } = protectInlineCode(noFences);
  const restoreAll = (s: string) => restoreFencedCode(restoreInlineCode(s, spans), blocks);

  let cleaned = masked;

  // 1. <ElicitationsGroup message="..."> ... <Elicitation label="..." query="..."/> ... </ElicitationsGroup>
  const groupRe = /<ElicitationsGroup\b([^>]*)>([\s\S]*?)<\/ElicitationsGroup>/gi;
  cleaned = cleaned.replace(groupRe, (_full, attrs: string, inner: string) => {
    const message = readAttr(attrs, "message");
    const items: ElicitationItem[] = [];
    const itemRe = /<Elicitation\b([^>]*)\/?>/gi;
    let im: RegExpExecArray | null;
    while ((im = itemRe.exec(inner)) !== null) {
      const label = readAttr(im[1], "label");
      const query = readAttr(im[1], "query") ?? label;
      if (label && query) {
        items.push({ label: restoreAll(label), query: restoreAll(query) });
      }
    }
    if (items.length > 0) {
      groups.push({ message: message ? restoreAll(message) : null, items });
    }
    return "";
  });

  // 2. Standalone <FollowUp label="..." query="..."/>
  const followUpItems: ElicitationItem[] = [];
  const followUpRe = /<FollowUp\b([^>]*)\/?>/gi;
  cleaned = cleaned.replace(followUpRe, (_full, attrs: string) => {
    const label = readAttr(attrs, "label");
    const query = readAttr(attrs, "query") ?? label;
    if (label && query) {
      followUpItems.push({ label: restoreAll(label), query: restoreAll(query) });
    }
    return "";
  });
  if (followUpItems.length > 0) {
    groups.push({ message: null, items: followUpItems });
  }

  // 3. Strip internal Gemini placeholder URLs (http and https) and [file-tag: ...] markers
  cleaned = cleaned.replace(
    /^[ \t]*https?:\/\/googleusercontent\.com\/(?:image_generation_content\/|immersive_entry_chip\/|image_collection\/|map_content\/|youtube_content\/|deep_research_confirmation_content\/|action_card_content\/|audio_gen_chip\/|generated_music_content\/|generated_video_content\/|image_agent_tag_|lmdx_image\/|file_content\/)\S*[ \t]*$/gm,
    "",
  );
  cleaned = cleaned.replace(/^[ \t]*\[file-tag:[^\]]+\][ \t]*$/gm, "");

  // 3b. Custom <Image alt="..." caption="..." src="..."/> tags -> resolved in step 5 as image segments
  // 4. Inline <Expansion term="...">body</Expansion> -> clean readable emphasis
  cleaned = cleaned.replace(
    /<Expansion\b([^>]*)>([\s\S]*?)<\/Expansion>/gi,
    (_full, attrs: string, inner: string) => {
      const term = readAttr(attrs, "term") ?? readAttr(attrs, "title");
      const body = inner.trim();
      if (term && body) return `**${term}** *(${body})*`;
      return term ?? body;
    },
  );

  // 5. Split into ordered segments for <Steps>, <Timeline>, <Callout>, <TemplateWidget>, <Image>
  const segments: ContentSegment[] = [];
  const blockRe =
    /<Steps\b[^>]*>([\s\S]*?)<\/Steps>|<Timeline\b[^>]*>([\s\S]*?)<\/Timeline>|<Callout\b([^>]*)>([\s\S]*?)<\/Callout>|<TemplateWidget\b([^>]*)>([\s\S]*?)<\/TemplateWidget>|<Image\b([^>]*?)(?:\/>|>([\s\S]*?)<\/Image>)/gi;
  let lastIdx = 0;
  let bm: RegExpExecArray | null;
  while ((bm = blockRe.exec(cleaned)) !== null) {
    const before = restoreAll(cleaned.slice(lastIdx, bm.index)).trim();
    if (before) {
      segments.push({ type: "markdown", content: before });
    }
    if (bm[1] !== undefined) {
      const items = parseStepsBlock(restoreAll(bm[1]));
      if (items.length > 0) segments.push({ type: "steps", items });
    } else if (bm[2] !== undefined) {
      const items = parseTimelineBlock(restoreAll(bm[2]));
      if (items.length > 0) segments.push({ type: "timeline", items });
    } else if (bm[4] !== undefined) {
      segments.push({
        type: "callout",
        item: {
          title: readAttr(bm[3] ?? "", "title"),
          kind: readAttr(bm[3] ?? "", "type") ?? "info",
          bodyMd: restoreAll(bm[4]).trim(),
        },
      });
    } else if (bm[6] !== undefined) {
      const attrs = bm[5] ?? "";
      const title = readAttr(attrs, "header_title") ?? tCore("checklistFallback");
      const templateName = (readAttr(attrs, "templateName") ?? "").toLowerCase();
      const rawInner = restoreAll(bm[6]).trim();
      const jsonMatch = /```(?:json)?\s*([\s\S]*?)```/i.exec(rawInner);
      const jsonText = (jsonMatch?.[1] ?? rawInner).trim();
      let parsedChecklist: ChecklistBlock | null = null;
      if (templateName === "checklist" || jsonText.startsWith("{")) {
        try {
          const obj = JSON.parse(jsonText) as Record<string, unknown>;
          if (Array.isArray(obj.items)) {
            const items: ChecklistItem[] = obj.items
              .filter((x): x is Record<string, unknown> => !!x && typeof x === "object")
              .map((x, idx) => ({
                id: typeof x.id === "string" ? x.id : `item_${idx}`,
                label: typeof x.label === "string" ? x.label : "",
                sublines: Array.isArray(x.sublines)
                  ? x.sublines.filter((s): s is string => typeof s === "string")
                  : [],
                category: typeof x.category === "string" ? x.category : "",
                checked: Boolean(x.checked),
              }))
              .filter((x) => x.label.length > 0);
            if (items.length > 0) {
              const cats = Array.isArray(obj.categories)
                ? obj.categories.filter((c): c is string => typeof c === "string")
                : Array.from(new Set(items.map((it) => it.category).filter(Boolean)));
              parsedChecklist = { title, categories: cats, items };
            }
          }
        } catch {
          // Leave fallback below
        }
      }
      if (parsedChecklist) {
        segments.push({ type: "checklist", data: parsedChecklist });
      } else {
        segments.push({
          type: "mini_app_fallback",
          data: { title, templateName: templateName || "mini-app" },
        });
      }
    } else if (bm[7] !== undefined) {
      const attrs = bm[7];
      const alt = readAttr(attrs, "alt");
      const caption = readAttr(attrs, "caption");
      const src = readAttr(attrs, "src");
      const isGenerated = Boolean(src && src.startsWith("image_generation_content/"));
      if (src) {
        const srcTail = src.split("/").pop() ?? src;
        const matched = attachments.find(
          (a) =>
            a.id === src ||
            a.id.endsWith(`/${srcTail}`) ||
            a.id === `image_generation_content/${srcTail}` ||
            a.filename.startsWith(src) ||
            (isGenerated &&
              a.mime_type.startsWith("image/") &&
              a.filename.startsWith("watermarked_img_")),
        );
        const resolvedUrl =
          matched && matched.relative_path
            ? resolveMediaUrl
              ? resolveMediaUrl(matched.relative_path)
              : matched.relative_path
            : /^https?:\/\//i.test(src)
              ? src
              : null;
        if (matched) {
          inlineAttachmentIds.push(matched.id);
        }
        if (resolvedUrl) {
          segments.push({
            type: "image",
            image: {
              url: resolvedUrl,
              alt: alt ?? caption ?? "",
              caption,
              kind: isGenerated ? "generated" : "search",
            },
          });
        } else {
          const label = caption ?? alt;
          if (label) {
            segments.push({ type: "markdown", content: `*🖼 ${label}*` });
          }
        }
      } else {
        const label = caption ?? alt;
        if (label) {
          segments.push({ type: "markdown", content: `*🖼 ${label}*` });
        }
      }
    }
    lastIdx = bm.index + bm[0].length;
  }
  const tail = restoreAll(cleaned.slice(lastIdx)).trim();
  if (tail) {
    segments.push({ type: "markdown", content: tail });
  }

  return {
    cleanedMd: restoreAll(cleaned).trimEnd(),
    segments,
    groups,
    inlineAttachmentIds,
  };
}

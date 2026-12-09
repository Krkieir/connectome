import type { AttachmentRef } from "../api/types";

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

export type ContentSegment =
  | { type: "markdown"; content: string }
  | { type: "steps"; items: StepItem[] }
  | { type: "timeline"; items: TimelineEventItem[] }
  | { type: "callout"; item: CalloutItem };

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
    const title = readAttr(m[1], "title") ?? `Шаг ${items.length + 1}`;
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
 * Extracts Gemini custom UI tags (`<ElicitationsGroup>`, `<FollowUp>`, `<Steps>`,
 * `<Timeline>`, `<Callout>`, `<Expansion>`) and strips internal placeholder URLs.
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
  let cleaned = contentMd;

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
        items.push({ label, query });
      }
    }
    if (items.length > 0) {
      groups.push({ message, items });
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
      followUpItems.push({ label, query });
    }
    return "";
  });
  if (followUpItems.length > 0) {
    groups.push({ message: null, items: followUpItems });
  }

  // 3. Strip internal Gemini placeholder URLs
  cleaned = cleaned.replace(
    /^http:\/\/googleusercontent\.com\/(?:image_generation_content|immersive_entry_chip|image_collection|map_content|youtube_content|deep_research_confirmation_content|generated_music_content|generated_video_content)\/\S*$/gm,
    "",
  );

  // 3b. Custom <Image alt="..." caption="..." src="..."/> tags
  cleaned = cleaned.replace(
    /<Image\b([^>]*?)(?:\/>|>([\s\S]*?)<\/Image>)/gi,
    (_full, attrs: string) => {
      const alt = readAttr(attrs, "alt");
      const caption = readAttr(attrs, "caption");
      const src = readAttr(attrs, "src");
      if (src) {
        const matched = attachments.find(
          (a) => a.id === src || a.filename.startsWith(src),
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
          const label = caption ?? alt ?? "";
          return caption
            ? `\n\n![${alt ?? caption}](${resolvedUrl})\n*${caption}*\n\n`
            : `\n\n![${label}](${resolvedUrl})\n\n`;
        }
      }
      const label = caption ?? alt;
      return label ? `\n\n*🖼 ${label}*\n\n` : "";
    },
  );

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

  // 5. Split into ordered segments for <Steps>, <Timeline>, <Callout>
  const segments: ContentSegment[] = [];
  const blockRe =
    /<Steps\b[^>]*>([\s\S]*?)<\/Steps>|<Timeline\b[^>]*>([\s\S]*?)<\/Timeline>|<Callout\b([^>]*)>([\s\S]*?)<\/Callout>/gi;
  let lastIdx = 0;
  let bm: RegExpExecArray | null;
  while ((bm = blockRe.exec(cleaned)) !== null) {
    const before = cleaned.slice(lastIdx, bm.index).trim();
    if (before) {
      segments.push({ type: "markdown", content: before });
    }
    if (bm[1] !== undefined) {
      const items = parseStepsBlock(bm[1]);
      if (items.length > 0) segments.push({ type: "steps", items });
    } else if (bm[2] !== undefined) {
      const items = parseTimelineBlock(bm[2]);
      if (items.length > 0) segments.push({ type: "timeline", items });
    } else if (bm[4] !== undefined) {
      segments.push({
        type: "callout",
        item: {
          title: readAttr(bm[3] ?? "", "title"),
          kind: readAttr(bm[3] ?? "", "type") ?? "info",
          bodyMd: bm[4].trim(),
        },
      });
    }
    lastIdx = bm.index + bm[0].length;
  }
  const tail = cleaned.slice(lastIdx).trim();
  if (tail) {
    segments.push({ type: "markdown", content: tail });
  }

  return {
    cleanedMd: cleaned.trimEnd(),
    segments,
    groups,
    inlineAttachmentIds,
  };
}

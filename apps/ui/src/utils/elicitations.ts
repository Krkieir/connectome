export interface ElicitationItem {
  label: string;
  query: string;
}

export interface ElicitationGroup {
  message: string | null;
  items: ElicitationItem[];
}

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

/**
 * Extracts Gemini `<ElicitationsGroup>` and `<FollowUp>` blocks from `content_md`
 * and returns the cleaned markdown plus structured groups for Material 3 pill rendering.
 */
export function extractElicitations(contentMd: string): {
  cleanedMd: string;
  groups: ElicitationGroup[];
} {
  const groups: ElicitationGroup[] = [];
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

  return {
    cleanedMd: cleaned.trimEnd(),
    groups,
  };
}

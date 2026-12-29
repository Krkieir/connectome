import { useEffect, useState } from "react";
import { Check, Copy, ExternalLink } from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  ChatDocument,
  ChatPassportFacet,
  ChatProjectContextLink,
  GoogleAccountSummary,
  ProjectSummary,
} from "../api/types";
import { extractChatMetadataAccount, resolveChatAccountLabel } from "../utils/accounts";
import { getProviderLabel } from "../utils/providers";
import { getIntlLocale, useTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";
import { ProjectPicker } from "./ProjectPicker";

/** The project a chat belongs to and what the archive knows about its topic. */
export function ChatProjectSection({
  chat,
  client,
  onChanged,
}: {
  chat: ChatDocument;
  client: ApiClient;
  onChanged: () => void;
}) {
  const t = useTranslator(chatDict);
  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [currentProject, setCurrentProject] = useState<ProjectSummary | null>(null);
  const [passportIntent, setPassportIntent] = useState<string | null>(null);
  const [passportArtifacts, setPassportArtifacts] = useState<string[]>([]);
  const [passportFacets, setPassportFacets] = useState<ChatPassportFacet[]>([]);
  const [contextLinks, setContextLinks] = useState<ChatProjectContextLink[]>([]);

  const loadProjectContext = async () => {
    try {
      const [projList, graph, inbox] = await Promise.all([
        client.listProjects(),
        client.getGraph(),
        client.listInboxChats(500, 0),
      ]);
      setProjects(projList);
      const node = graph.nodes.find((n) => n.chat_id === chat.id);
      const linkedIds = node?.project_ids ?? [];
      const pid = linkedIds[0] ?? null;
      if (pid) {
        const matched = projList.find((p) => p.id === pid) ?? null;
        setCurrentProject(matched);
        const pChats = await client.listProjectChats(pid);
        const item = pChats.find((c) => c.chat_id === chat.id);
        setPassportIntent(item?.intent ?? null);
        setPassportArtifacts(item?.artifacts ?? []);
        setContextLinks(
          linkedIds
            .map((lid) => {
              const p = projList.find((x) => x.id === lid);
              if (!p) return null;
              return {
                project_id: p.id,
                project_name: p.name,
                project_kind: p.kind ?? "project",
                project_status: p.status,
                role: lid === pid ? (item?.role ?? "primary") : "facet",
                context_note: lid === pid ? item?.context_note : null,
                confidence: item?.confidence ?? 1,
                is_manual: Boolean(item?.is_manual),
                source: item?.source ?? "reduce",
              } as ChatProjectContextLink;
            })
            .filter((x): x is ChatProjectContextLink => x !== null),
        );
        setPassportFacets([]);
      } else {
        setCurrentProject(null);
        setContextLinks([]);
        const inboxItem = inbox.find((i) => i.chat_id === chat.id);
        setPassportIntent(inboxItem?.intent ?? null);
        setPassportArtifacts(inboxItem?.artifacts ?? []);
        setPassportFacets(inboxItem?.facets ?? []);
      }
    } catch {
      // Ignore if backend unavailable
    }
  };

  useEffect(() => {
    void loadProjectContext();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat.id, client]);

  const secondary = contextLinks.filter((l) => l.project_id !== currentProject?.id);
  const chips = [
    ...secondary.map((l) => ({ key: l.project_id, text: l.project_name, hint: l.context_note })),
    ...passportFacets.map((f, i) => ({ key: `${f.topic}-${i}`, text: f.topic, hint: f.summary })),
    ...passportArtifacts.slice(0, 6).map((a) => ({ key: a, text: a, hint: null })),
  ];

  return (
    <div className="field-group">
      <div className="ct-field-head">
        <label>{t("project")}</label>
        <ProjectPicker
          client={client}
          chatId={chat.id}
          currentProjectId={currentProject?.id ?? null}
          projects={projects}
          compact
          label={currentProject ? t("change") : t("select")}
          onAssigned={() => {
            void loadProjectContext();
            onChanged();
          }}
        />
      </div>
      <div className="ct-project-card">
        <strong>{currentProject?.name ?? t("noProject")}</strong>
        {passportIntent && <p>{passportIntent}</p>}
        {chips.length > 0 && (
          <div className="proj-anchors-list">
            {chips.map((c) => (
              <span key={c.key} className="proj-anchor-chip" title={c.hint ?? undefined}>
                {c.text}
              </span>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

/** Facts about a chat; the technical ones are folded away. */
export function ChatDetails({
  chat,
  accounts,
}: {
  chat: ChatDocument;
  accounts: GoogleAccountSummary[];
}) {
  const t = useTranslator(chatDict);
  const [copied, setCopied] = useState<string | null>(null);
  const nodes = Object.values(chat.nodes);
  const count = (role: string) => nodes.filter((n) => n.role === role).length;
  const attachments = nodes.reduce((sum, n) => sum + n.attachments.length, 0);
  const widgets = nodes.reduce((sum, n) => sum + n.widgets.length, 0);
  const branches = nodes.filter((n) => n.children_ids.length > 1).length + 1;
  const meta = extractChatMetadataAccount(chat.metadata);
  const deviceName =
    chat.metadata &&
    typeof chat.metadata === "object" &&
    typeof (chat.metadata as Record<string, unknown>).device_name === "string"
      ? String((chat.metadata as Record<string, unknown>).device_name).trim()
      : "";
  const account = resolveChatAccountLabel(
    accounts,
    chat.provider,
    meta.account_id,
    meta.account_label,
  );
  const date = (iso: string) =>
    new Date(iso).toLocaleString(getIntlLocale(), { dateStyle: "medium", timeStyle: "short" });

  const facts: [string, string][] = [
    [t("detailProvider"), getProviderLabel(chat.provider)],
    ...(account ? [[t("detailAccount"), account] as [string, string]] : []),
    ...(deviceName ? [[t("detailDevice"), deviceName] as [string, string]] : []),
    ...(chat.model ? [[t("detailModel"), chat.model] as [string, string]] : []),
    [t("detailCreated"), date(chat.created_at)],
    [t("detailUpdated"), date(chat.updated_at)],
    [
      t("detailMessages"),
      t("detailMessagesValue", {
        total: nodes.length,
        user: count("user"),
        assistant: count("assistant"),
      }),
    ],
    ...(branches > 1 ? [[t("detailBranches"), String(branches)] as [string, string]] : []),
    ...(attachments ? [[t("detailAttachments"), String(attachments)] as [string, string]] : []),
    ...(widgets ? [[t("detailWidgets"), String(widgets)] as [string, string]] : []),
  ];
  const ids: [string, string][] = [
    [t("detailArchiveId"), chat.id],
    [t("detailProviderId"), chat.external_id],
    [t("detailContentHash"), chat.content_hash],
  ];

  return (
    <>
      <dl className="ct-facts">
        {facts.map(([k, v]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd>{v}</dd>
          </div>
        ))}
      </dl>
      {chat.source_url && (
        <a className="gem-info-link" href={chat.source_url} target="_blank" rel="noreferrer">
          {t("openOriginalIn", { provider: getProviderLabel(chat.provider) })}
          <ExternalLink size={12} />
        </a>
      )}
      <details className="ct-more">
        <summary>{t("technicalDetails")}</summary>
        <dl className="ct-facts">
          {ids.map(([k, v]) => (
            <div key={k}>
              <dt>{k}</dt>
              <dd className="mono">
                <span title={v}>{v}</span>
                <button
                  type="button"
                  className="gem-icon-btn-xs"
                  title={t("copyField", { label: k })}
                  onClick={() => {
                    void navigator.clipboard.writeText(v);
                    setCopied(k);
                    window.setTimeout(() => setCopied(null), 1500);
                  }}
                >
                  {copied === k ? <Check size={12} /> : <Copy size={12} />}
                </button>
              </dd>
            </div>
          ))}
        </dl>
      </details>
    </>
  );
}

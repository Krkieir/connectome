import { useEffect, useMemo, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Copy,
  CornerDownRight,
  Download,
  FileText,
  Paperclip,
  Sparkles,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  AttachmentRef,
  ChatDocument,
  MessageNode,
  VerifiedCitation,
} from "../api/types";
import { extractElicitations } from "../utils/elicitations";
import {
  BatchTagPreviewCard,
  type BatchTagMetadataPayload,
} from "./BatchTagPreviewCard";
import { GeminiSparkle } from "./GeminiSparkle";
import { MarkdownView } from "./MarkdownView";
import { WidgetFrame } from "./WidgetFrame";

const SYNTHETIC_IMAGE_RE = /^image_\d+\.jpg$/i;

function isEmptyOrRemoteSynthetic(att: AttachmentRef): boolean {
  const isRemote = /^https?:\/\//i.test(att.relative_path);
  return SYNTHETIC_IMAGE_RE.test(att.filename) && (att.size_bytes === 0 || isRemote || !att.sha256);
}

function displayAttachmentFilename(att: AttachmentRef): string {
  const m = /^image_(\d+)\.jpg$/i.exec(att.filename);
  if (!m || att.mime_type.startsWith("image/")) {
    return att.filename;
  }
  const dot = att.relative_path.lastIndexOf(".");
  if (dot > 0 && dot < att.relative_path.length - 1) {
    const ext = att.relative_path.slice(dot + 1).toLowerCase();
    if (ext && ext !== "jpg" && ext !== "jpeg" && ext !== "bin" && /^[a-z0-9]{1,10}$/.test(ext)) {
      return `document_${m[1]}.${ext}`;
    }
  }
  if (att.mime_type === "application/pdf") return `document_${m[1]}.pdf`;
  return att.filename;
}

function docBadgeLabel(att: AttachmentRef, displayName: string): string {
  const lower = displayName.toLowerCase();
  const dot = lower.lastIndexOf(".");
  if (dot > 0 && dot < lower.length - 1) {
    return lower.slice(dot + 1).toUpperCase().slice(0, 5);
  }
  if (att.mime_type === "application/pdf") return "PDF";
  if (att.mime_type.includes("wordprocessingml") || att.mime_type === "application/msword") return "DOCX";
  if (att.mime_type.includes("spreadsheetml") || att.mime_type === "application/vnd.ms-excel") return "XLSX";
  if (att.mime_type.includes("presentationml") || att.mime_type === "application/vnd.ms-powerpoint") return "PPTX";
  return "FILE";
}

function AttachmentGallery({
  attachments,
  client,
  onOpenLightbox,
  sourceUrl,
  timestamp,
}: {
  attachments: AttachmentRef[];
  client: ApiClient;
  onOpenLightbox: (url: string) => void;
  sourceUrl?: string | null;
  timestamp?: string | null;
}) {
  const [failedIds, setFailedIds] = useState<Record<string, boolean>>({});

  const visible = useMemo(() => {
    const seenSha = new Set<string>();
    return attachments.filter((att) => {
      if (isEmptyOrRemoteSynthetic(att)) return false;
      if (att.sha256) {
        if (seenSha.has(att.sha256)) return false;
        seenSha.add(att.sha256);
      }
      if (failedIds[att.id] && SYNTHETIC_IMAGE_RE.test(att.filename)) {
        return false;
      }
      return true;
    });
  }, [attachments, failedIds]);

  if (visible.length === 0) return null;

  return (
    <div className="attachments-row">
      {visible.map((att) => {
        const isRemote = /^https?:\/\//i.test(att.relative_path);
        const hasLocalBytes = att.size_bytes > 0 || (!!att.sha256 && !isRemote);
        const isImg =
          att.mime_type.startsWith("image/") &&
          !!att.relative_path &&
          hasLocalBytes &&
          !failedIds[att.id];
        const url = att.relative_path ? client.mediaUrl(att.relative_path) : "";
        if (isImg && url) {
          return (
            <button
              key={att.id}
              type="button"
              className="attachment-thumb"
              onClick={() => onOpenLightbox(url)}
            >
              <img
                src={url}
                alt={att.filename}
                loading="lazy"
                onError={() =>
                  setFailedIds((prev) => (prev[att.id] ? prev : { ...prev, [att.id]: true }))
                }
              />
              <span>{att.filename}</span>
            </button>
          );
        }
        const sizeLabel =
          att.size_bytes > 0
            ? att.size_bytes < 1024 * 1024
              ? `${(att.size_bytes / 1024).toFixed(1)} KB`
              : `${(att.size_bytes / (1024 * 1024)).toFixed(1)} MB`
            : "";
        const timeLabel = timestamp
          ? new Date(timestamp).toLocaleString("ru-RU", {
              day: "numeric",
              month: "short",
              hour: "2-digit",
              minute: "2-digit",
            })
          : "";
        const displayName = displayAttachmentFilename(att);
        const isDocCard =
          att.id.startsWith("chip_") ||
          att.mime_type === "application/pdf" ||
          att.mime_type.includes("officedocument") ||
          !url;
        const openHref = url || sourceUrl || "";

        if (isDocCard) {
          const badge = docBadgeLabel(att, displayName);
          const subtitle = [sizeLabel, !url && timeLabel ? timeLabel : "", !url && sourceUrl ? "Gemini" : ""]
            .filter(Boolean)
            .join(" · ");
          return (
            <div key={att.id} className="attachment-doc-card">
              <div className="attachment-doc-badge" aria-hidden="true">
                <FileText size={16} />
                <span>{badge}</span>
              </div>
              <div className="attachment-doc-meta">
                <div className="attachment-doc-title" title={displayName}>
                  {displayName}
                </div>
                {subtitle && <div className="attachment-doc-sub">{subtitle}</div>}
              </div>
              {openHref && (
                <a
                  href={openHref}
                  target="_blank"
                  rel="noopener noreferrer"
                  download={url ? displayName : undefined}
                  className="attachment-doc-open-btn"
                >
                  Открыть
                </a>
              )}
            </div>
          );
        }

        if (url) {
          return (
            <a
              key={att.id}
              href={url}
              target="_blank"
              rel="noopener noreferrer"
              download={att.filename}
              className="attachment-chip attachment-chip-link"
              title={`${att.filename}${att.mime_type ? ` (${att.mime_type})` : ""}${sizeLabel ? ` · ${sizeLabel}` : ""}`}
            >
              <FileText size={13} />
              <span>{att.filename}</span>
              {sizeLabel && <span className="attachment-chip-size">{sizeLabel}</span>}
              <Download size={12} />
            </a>
          );
        }
        return (
          <div key={att.id} className="attachment-chip">
            <Paperclip size={13} />
            <span>{att.filename}</span>
          </div>
        );
      })}
    </div>
  );
}

interface BranchStep {
  node: MessageNode;
  siblingsCount: number;
  siblingIndex: number;
  parentKey: string;
}

function buildActivePathSet(chat: ChatDocument): Set<string> {
  const set = new Set<string>();
  let cursor = chat.active_leaf_id;
  while (cursor) {
    if (set.has(cursor)) break;
    set.add(cursor);
    cursor = chat.nodes[cursor]?.parent_id ?? null;
  }
  return set;
}

export function ChatView({
  chat,
  widgetUrls,
  client,
  onActiveLeafChange,
  onQuickExport,
  onOpenChat,
  onBatchTagApplied,
}: {
  chat: ChatDocument;
  widgetUrls: Record<string, string>;
  client: ApiClient;
  onActiveLeafChange?: (leafId: string | null) => void;
  onQuickExport?: () => void;
  onOpenChat?: (chatId: string) => void;
  onBatchTagApplied?: () => void;
}) {
  const [branchChoices, setBranchChoices] = useState<Record<string, number>>({});
  const [expandedThinking, setExpandedThinking] = useState<Record<string, boolean>>({});
  const [expandedUserMsgs, setExpandedUserMsgs] = useState<Record<string, boolean>>({});
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [copiedQueryKey, setCopiedQueryKey] = useState<string | null>(null);
  const [lightboxUrl, setLightboxUrl] = useState<string | null>(null);

  useEffect(() => {
    setBranchChoices({});
    setExpandedThinking({});
    setExpandedUserMsgs({});
  }, [chat.id]);

  const activeSet = useMemo(() => buildActivePathSet(chat), [chat]);

  const steps = useMemo<BranchStep[]>(() => {
    const out: BranchStep[] = [];
    if (chat.root_ids.length === 0) return out;

    const defaultRootIdx = Math.max(
      0,
      chat.root_ids.findIndex((id) => activeSet.has(id)),
    );
    const rootIdx = Math.min(
      branchChoices["__root__"] ?? defaultRootIdx,
      chat.root_ids.length - 1,
    );
    let currentId: string | undefined = chat.root_ids[rootIdx];
    let currentSiblingsCount = chat.root_ids.length;
    let currentSiblingIdx = rootIdx;
    let currentParentKey = "__root__";

    const visited = new Set<string>();
    while (currentId && !visited.has(currentId)) {
      visited.add(currentId);
      const node: MessageNode | undefined = chat.nodes[currentId];
      if (!node) break;

      out.push({
        node,
        siblingsCount: currentSiblingsCount,
        siblingIndex: currentSiblingIdx,
        parentKey: currentParentKey,
      });

      if (node.children_ids.length === 0) break;
      const defaultChildIdx = Math.max(
        0,
        node.children_ids.findIndex((id) => activeSet.has(id)),
      );
      const chosenIdx = Math.min(
        branchChoices[node.id] ?? defaultChildIdx,
        node.children_ids.length - 1,
      );
      currentParentKey = node.id;
      currentSiblingsCount = node.children_ids.length;
      currentSiblingIdx = chosenIdx;
      currentId = node.children_ids[chosenIdx];
    }

    return out;
  }, [chat, activeSet, branchChoices]);

  const currentLeafId = steps.length > 0 ? steps[steps.length - 1].node.id : null;
  useEffect(() => {
    onActiveLeafChange?.(currentLeafId);
  }, [currentLeafId, onActiveLeafChange]);

  const shiftBranch = (
    parentKey: string,
    currentIdx: number,
    count: number,
    delta: number,
  ) => {
    const next = (currentIdx + delta + count) % count;
    setBranchChoices((prev) => ({ ...prev, [parentKey]: next }));
  };

  const handleCopyMessage = async (node: MessageNode) => {
    try {
      await navigator.clipboard.writeText(node.content_md);
      setCopiedId(node.id);
      setTimeout(() => setCopiedId((id) => (id === node.id ? null : id)), 1500);
    } catch {
      // Ignore clipboard failures
    }
  };

  return (
    <div className="gem-chat-scroll">
      <div className="gem-chat-column">
        {steps.map(({ node, siblingsCount, siblingIndex, parentKey }) => {
          const isThinkingOpen = Boolean(expandedThinking[node.id]);

          if (node.role === "user") {
            const isLongPrompt =
              node.content_md.length > 360 || node.content_md.split("\n").length > 6;
            const isUserExpanded = Boolean(expandedUserMsgs[node.id]);

            return (
              <div key={node.id} className="gem-turn gem-turn-user">
                <div
                  className={`gem-user-bubble ${isLongPrompt ? "collapsible" : ""} ${isLongPrompt && !isUserExpanded ? "collapsed" : ""}`}
                >
                  <div className="gem-user-bubble-inner">
                    <MarkdownView content={node.content_md} />
                  </div>
                  {isLongPrompt && (
                    <button
                      type="button"
                      className="gem-user-expand-btn"
                      onClick={() =>
                        setExpandedUserMsgs((prev) => ({
                          ...prev,
                          [node.id]: !isUserExpanded,
                        }))
                      }
                      title={isUserExpanded ? "Свернуть" : "Развернуть"}
                    >
                      <ChevronDown
                        size={14}
                        className={`gem-thinking-chevron ${isUserExpanded ? "open" : ""}`}
                      />
                      <span>{isUserExpanded ? "Свернуть" : "Развернуть"}</span>
                    </button>
                  )}
                  <AttachmentGallery
                    attachments={node.attachments}
                    client={client}
                    onOpenLightbox={setLightboxUrl}
                  />
                </div>
                {siblingsCount > 1 && (
                  <div className="gem-branch-pill">
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      onClick={() =>
                        shiftBranch(parentKey, siblingIndex, siblingsCount, -1)
                      }
                      title="Предыдущая ветка"
                    >
                      <ChevronLeft size={13} />
                    </button>
                    <span>
                      {siblingIndex + 1} / {siblingsCount}
                    </span>
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      onClick={() =>
                        shiftBranch(parentKey, siblingIndex, siblingsCount, 1)
                      }
                      title="Следующая ветка"
                    >
                      <ChevronRight size={13} />
                    </button>
                  </div>
                )}
              </div>
            );
          }

          const {
            segments,
            groups: elicitationGroups,
            inlineAttachmentIds,
          } = extractElicitations(
            node.content_md,
            node.attachments,
            (rel) => client.mediaUrl(rel),
          );
          const remainingAttachments = node.attachments.filter(
            (att) => !inlineAttachmentIds.includes(att.id),
          );

          const handleCopyQuery = async (key: string, query: string) => {
            try {
              await navigator.clipboard.writeText(query);
              setCopiedQueryKey(key);
              setTimeout(
                () => setCopiedQueryKey((prev) => (prev === key ? null : prev)),
                1500,
              );
            } catch {
              // Ignore clipboard failures
            }
          };

          return (
            <div key={node.id} className="gem-turn gem-turn-model">
              <div className="gem-model-row">
                <div className="gem-model-avatar" title={chat.provider}>
                  <GeminiSparkle size={22} />
                </div>

                <div className="gem-model-body">
                  {node.thinking && node.thinking.trim().length > 0 && (
                    <div className="gem-thinking-wrap">
                      <button
                        type="button"
                        className={`gem-thinking-pill ${isThinkingOpen ? "open" : ""}`}
                        onClick={() =>
                          setExpandedThinking((prev) => ({
                            ...prev,
                            [node.id]: !isThinkingOpen,
                          }))
                        }
                      >
                        <Sparkles size={13} />
                        <span>Показать рассуждения</span>
                        <ChevronDown
                          size={14}
                          className={`gem-thinking-chevron ${isThinkingOpen ? "open" : ""}`}
                        />
                      </button>
                      {isThinkingOpen && (
                        <div className="gem-thinking-content">
                          <MarkdownView content={node.thinking} />
                        </div>
                      )}
                    </div>
                  )}

                  {segments.map((seg, sIdx) => {
                    if (seg.type === "markdown") {
                      return <MarkdownView key={sIdx} content={seg.content} />;
                    }
                    if (seg.type === "steps") {
                      return (
                        <div key={sIdx} className="gem-steps-card">
                          {seg.items.map((step, stIdx) => (
                            <div key={stIdx} className="gem-step-row">
                              <div className="gem-step-rail">
                                <span className="gem-step-num">{stIdx + 1}</span>
                                {stIdx < seg.items.length - 1 && (
                                  <span className="gem-step-line" />
                                )}
                              </div>
                              <div className="gem-step-content">
                                <div className="gem-step-head">
                                  <span className="gem-step-title">{step.title}</span>
                                  {step.subtitle && (
                                    <span className="gem-step-subtitle">
                                      {step.subtitle}
                                    </span>
                                  )}
                                </div>
                                {step.bodyMd && (
                                  <div className="gem-step-body">
                                    <MarkdownView content={step.bodyMd} />
                                  </div>
                                )}
                              </div>
                            </div>
                          ))}
                        </div>
                      );
                    }
                    if (seg.type === "timeline") {
                      return (
                        <div key={sIdx} className="gem-timeline-card">
                          {seg.items.map((ev, eIdx) => (
                            <div key={eIdx} className="gem-timeline-row">
                              <div className="gem-step-rail">
                                <span className="gem-timeline-dot" />
                                {eIdx < seg.items.length - 1 && (
                                  <span className="gem-step-line" />
                                )}
                              </div>
                              <div className="gem-step-content">
                                <div className="gem-step-head">
                                  {ev.time && (
                                    <span className="gem-step-subtitle">{ev.time}</span>
                                  )}
                                  {ev.title && (
                                    <span className="gem-step-title">{ev.title}</span>
                                  )}
                                </div>
                                {ev.bodyMd && (
                                  <div className="gem-step-body">
                                    <MarkdownView content={ev.bodyMd} />
                                  </div>
                                )}
                              </div>
                            </div>
                          ))}
                        </div>
                      );
                    }
                    return (
                      <div
                        key={sIdx}
                        className={`gem-callout gem-callout-${seg.item.kind}`}
                      >
                        {seg.item.title && (
                          <div className="gem-callout-title">{seg.item.title}</div>
                        )}
                        <MarkdownView content={seg.item.bodyMd} />
                      </div>
                    );
                  })}

                  {elicitationGroups.length > 0 && (
                    <div className="gem-elicitations-stack">
                      {elicitationGroups.map((group, gIdx) => (
                        <div key={gIdx} className="gem-elicitations-group">
                          {group.message && (
                            <div className="gem-elicitations-msg">
                              {group.message}
                            </div>
                          )}
                          <div className="gem-elicitations-chips">
                            {group.items.map((item, iIdx) => {
                              const chipKey = `${node.id}_${gIdx}_${iIdx}`;
                              const isCopied = copiedQueryKey === chipKey;
                              return (
                                <button
                                  key={chipKey}
                                  type="button"
                                  className="gem-elicitation-chip"
                                  onClick={() => handleCopyQuery(chipKey, item.query)}
                                  title={item.query}
                                >
                                  {isCopied ? (
                                    <Check size={14} className="gem-status-ok" />
                                  ) : (
                                    <CornerDownRight size={14} />
                                  )}
                                  <span>
                                    {isCopied ? "Скопировано" : item.label}
                                  </span>
                                </button>
                              );
                            })}
                          </div>
                        </div>
                      ))}
                    </div>
                  )}

                  <AttachmentGallery
                    attachments={remainingAttachments}
                    client={client}
                    onOpenLightbox={setLightboxUrl}
                    sourceUrl={chat.source_url}
                    timestamp={node.timestamp}
                  />

                  {node.widgets.length > 0 && (
                    <div className="widgets-stack">
                      {node.widgets.map((w) => (
                        <WidgetFrame
                          key={w.id}
                          widget={w}
                          widgetUrl={widgetUrls[w.sha256]}
                          client={client}
                        />
                      ))}
                    </div>
                  )}

                  {(() => {
                    const meta =
                      typeof node.metadata === "object" && node.metadata !== null
                        ? (node.metadata as Record<string, unknown>)
                        : null;
                    const batchTagMeta = meta?.batch_tag as
                      | BatchTagMetadataPayload
                      | undefined;
                    const citationsMeta = Array.isArray(meta?.citations)
                      ? (meta?.citations as VerifiedCitation[])
                      : [];
                    return (
                      <>
                        {citationsMeta.length > 0 && (
                          <div className="ai-citations-wrap">
                            <div className="ai-citations-label">
                              Проверенные источники ({citationsMeta.length}):
                            </div>
                            <div className="ai-citations-grid">
                              {citationsMeta.map((c, idx) => (
                                <button
                                  key={`${c.chat_id}_${c.node_id ?? idx}`}
                                  type="button"
                                  className="ai-citation-card"
                                  onClick={() => onOpenChat?.(c.chat_id)}
                                >
                                  <span className="ai-citation-title">{c.title}</span>
                                  <span className="ai-citation-snippet">
                                    {c.snippet}
                                  </span>
                                </button>
                              ))}
                            </div>
                          </div>
                        )}
                        {batchTagMeta &&
                          Array.isArray(batchTagMeta.candidates) &&
                          batchTagMeta.candidates.length > 0 && (
                            <div style={{ marginTop: 12 }}>
                              <BatchTagPreviewCard
                                client={client}
                                topic={batchTagMeta.topic}
                                tag={batchTagMeta.tag}
                                candidates={batchTagMeta.candidates}
                                onOpenChat={onOpenChat}
                                onApplied={onBatchTagApplied}
                              />
                            </div>
                          )}
                      </>
                    );
                  })()}

                  <div className="gem-model-actions">
                    <button
                      type="button"
                      className="gem-action-btn"
                      onClick={() => handleCopyMessage(node)}
                      title="Копировать ответ"
                    >
                      {copiedId === node.id ? <Check size={15} /> : <Copy size={15} />}
                    </button>

                    {siblingsCount > 1 && (
                      <div className="gem-branch-pill">
                        <button
                          type="button"
                          className="gem-icon-btn-xs"
                          onClick={() =>
                            shiftBranch(parentKey, siblingIndex, siblingsCount, -1)
                          }
                          title="Предыдущий вариант"
                        >
                          <ChevronLeft size={13} />
                        </button>
                        <span>
                          {siblingIndex + 1} / {siblingsCount}
                        </span>
                        <button
                          type="button"
                          className="gem-icon-btn-xs"
                          onClick={() =>
                            shiftBranch(parentKey, siblingIndex, siblingsCount, 1)
                          }
                          title="Следующий вариант"
                        >
                          <ChevronRight size={13} />
                        </button>
                      </div>
                    )}

                    {onQuickExport && (
                      <button
                        type="button"
                        className="gem-action-btn"
                        onClick={onQuickExport}
                        title="Экспорт ветки в Markdown"
                      >
                        <Download size={15} />
                      </button>
                    )}

                    {node.timestamp && (
                      <span className="gem-msg-time">
                        {new Date(node.timestamp).toLocaleTimeString([], {
                          hour: "2-digit",
                          minute: "2-digit",
                        })}
                      </span>
                    )}
                  </div>
                </div>
              </div>
            </div>
          );
        })}
      </div>

      {lightboxUrl && (
        <div className="modal-backdrop" onClick={() => setLightboxUrl(null)}>
          <div className="lightbox-wrap" onClick={(e) => e.stopPropagation()}>
            <button
              type="button"
              className="icon-btn lightbox-close"
              onClick={() => setLightboxUrl(null)}
            >
              <X size={20} />
            </button>
            <img src={lightboxUrl} alt="attachment preview" className="lightbox-img" />
          </div>
        </div>
      )}
    </div>
  );
}

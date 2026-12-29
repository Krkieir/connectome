import { useMemo, useState } from "react";
import { Check, Copy, Download, ShieldCheck, AlertTriangle } from "lucide-react";
import type { ArchiveDoctorReport, DoctorIssueKind } from "../api/types";
import { useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";

const ISSUE_KIND_ORDER: DoctorIssueKind[] = [
  "invalid_json",
  "invalid_path",
  "content_hash_mismatch",
  "hash_mismatch",
  "missing_media",
  "missing_widget",
  "missing_vendor",
  "orphaned_annotation",
  "orphaned_passport",
  "missing_project_ref",
];

function shortHash(value?: string | null): string | null {
  if (!value) return null;
  return value.length > 12 ? `${value.slice(0, 12)}…` : value;
}

export function ArchiveDoctorPanel({
  report,
  busy,
  onRun,
}: {
  report: ArchiveDoctorReport | null;
  busy: boolean;
  onRun: () => void;
}) {
  const t = useTranslator(settingsDict);
  const [kindFilter, setKindFilter] = useState<string>("all");
  const [copied, setCopied] = useState(false);

  const issueKinds = useMemo(() => {
    if (!report) return [];
    const counts = new Map<DoctorIssueKind, number>();
    for (const issue of report.issues) {
      counts.set(issue.kind, (counts.get(issue.kind) ?? 0) + 1);
    }
    return ISSUE_KIND_ORDER.filter((k) => counts.has(k)).map((k) => ({
      kind: k,
      count: counts.get(k) ?? 0,
    }));
  }, [report]);

  const filteredIssues = useMemo(() => {
    if (!report) return [];
    if (kindFilter === "all") return report.issues;
    return report.issues.filter((i) => i.kind === kindFilter);
  }, [report, kindFilter]);

  const copyJson = async () => {
    if (!report) return;
    try {
      await navigator.clipboard.writeText(JSON.stringify(report, null, 2));
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard may be unavailable in restricted contexts.
    }
  };

  const downloadJson = () => {
    if (!report) return;
    const blob = new Blob([JSON.stringify(report, null, 2)], {
      type: "application/json",
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `connectome-doctor-${new Date().toISOString().slice(0, 10)}.json`;
    a.click();
    URL.revokeObjectURL(url);
  };

  const c = report?.counts;
  const unrefMedia = report?.unreferenced_media ?? [];
  const unrefVendor = report?.unreferenced_vendor ?? [];

  return (
    <div className="ct-setting">
      <h3>{t("archiveDoctor")}</h3>
      <p>{t("archiveDoctorDesc")}</p>
      <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
        <button
          type="button"
          className="btn-secondary"
          onClick={onRun}
          disabled={busy}
        >
          <ShieldCheck size={15} />
          <span>{t("archiveDoctorRun")}</span>
        </button>
        {report && (
          <>
            <button type="button" className="btn-secondary" onClick={() => void copyJson()}>
              {copied ? <Check size={14} /> : <Copy size={14} />}
              <span>{copied ? t("archiveDoctorCopied") : t("archiveDoctorCopyJson")}</span>
            </button>
            <button type="button" className="btn-secondary" onClick={downloadJson}>
              <Download size={14} />
              <span>{t("archiveDoctorDownloadJson")}</span>
            </button>
          </>
        )}
      </div>

      {report && c && (
        <div
          style={{
            marginTop: 12,
            display: "flex",
            flexDirection: "column",
            gap: 10,
            fontSize: 12,
          }}
        >
          <div
            style={{
              display: "flex",
              alignItems: "center",
              gap: 6,
              fontWeight: 600,
              color: report.ok ? "var(--ct-ok, #22c55e)" : "var(--ct-warn, #f59e0b)",
            }}
          >
            {report.ok ? <ShieldCheck size={15} /> : <AlertTriangle size={15} />}
            <span>
              {report.ok ? t("archiveDoctorStatusHealthy") : t("archiveDoctorStatusIssues")}
            </span>
          </div>

          <div style={{ color: "var(--ct-text-muted)", lineHeight: 1.5 }}>
            {t("archiveDoctorSummaryLine", {
              chats: c.chats,
              annotations: c.annotations,
              projects: c.projects,
              passports: c.passports,
              media: c.media_files,
              vendor: c.vendor_files,
              widgets: c.widgets,
            })}
          </div>

          {report.issues.length === 0 ? (
            <div style={{ color: "var(--ct-text-muted)" }}>{t("archiveDoctorNoIssues")}</div>
          ) : (
            <div>
              <div style={{ fontWeight: 600, marginBottom: 6 }}>
                {t("archiveDoctorIssuesTitle", { count: report.issues.length })}
              </div>
              {issueKinds.length > 1 && (
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap", marginBottom: 6 }}>
                  <button
                    type="button"
                    className={kindFilter === "all" ? "chip active" : "chip"}
                    onClick={() => setKindFilter("all")}
                    style={{ fontSize: 11, padding: "2px 8px" }}
                  >
                    {t("archiveDoctorFilterAll")} ({report.issues.length})
                  </button>
                  {issueKinds.map(({ kind, count }) => (
                    <button
                      key={kind}
                      type="button"
                      className={kindFilter === kind ? "chip active" : "chip"}
                      onClick={() => setKindFilter(kind)}
                      style={{ fontSize: 11, padding: "2px 8px" }}
                    >
                      {kind} ({count})
                    </button>
                  ))}
                </div>
              )}
              <div
                style={{
                  maxHeight: 220,
                  overflowY: "auto",
                  border: "1px solid var(--ct-border, rgba(255,255,255,0.1))",
                  borderRadius: 8,
                  padding: 8,
                  display: "flex",
                  flexDirection: "column",
                  gap: 6,
                }}
              >
                {filteredIssues.map((issue, idx) => (
                  <div
                    key={`${issue.kind}-${issue.path}-${issue.ref_path ?? ""}-${idx}`}
                    style={{
                      display: "flex",
                      flexDirection: "column",
                      gap: 2,
                      paddingBottom: idx < filteredIssues.length - 1 ? 6 : 0,
                      borderBottom:
                        idx < filteredIssues.length - 1
                          ? "1px solid var(--ct-border, rgba(255,255,255,0.06))"
                          : "none",
                    }}
                  >
                    <div style={{ display: "flex", gap: 6, flexWrap: "wrap", alignItems: "center" }}>
                      <code
                        style={{
                          fontSize: 10.5,
                          padding: "1px 5px",
                          borderRadius: 4,
                          background: "rgba(245,158,11,0.14)",
                        }}
                      >
                        {issue.kind}
                      </code>
                      <code style={{ fontSize: 11 }}>{issue.path}</code>
                      {issue.ref_path && (
                        <code style={{ fontSize: 11, color: "var(--ct-text-muted)" }}>
                          → {issue.ref_path}
                        </code>
                      )}
                    </div>
                    <div style={{ color: "var(--ct-text-muted)", fontSize: 11 }}>
                      {issue.detail}
                      {issue.expected_sha256 && issue.actual_sha256 && (
                        <span>
                          {" "}
                          ({t("archiveDoctorExpectedLabel")} {shortHash(issue.expected_sha256)} /{" "}
                          {t("archiveDoctorActualLabel")} {shortHash(issue.actual_sha256)})
                        </span>
                      )}
                    </div>
                  </div>
                ))}
              </div>
              {report.truncated_issues > 0 && (
                <div style={{ marginTop: 4, color: "var(--ct-text-muted)", fontSize: 11 }}>
                  {t("archiveDoctorTruncated", { count: report.truncated_issues })}
                </div>
              )}
            </div>
          )}

          {report.unknown_blocks.length > 0 && (
            <details open={report.unknown_blocks.length <= 6}>
              <summary style={{ cursor: "pointer", fontWeight: 600 }}>
                {t("archiveDoctorUnknownTitle", { count: c.unknown_blocks_total })}
              </summary>
              <div
                style={{
                  marginTop: 6,
                  maxHeight: 180,
                  overflowY: "auto",
                  border: "1px solid var(--ct-border, rgba(255,255,255,0.1))",
                  borderRadius: 8,
                  padding: 8,
                  display: "flex",
                  flexDirection: "column",
                  gap: 6,
                }}
              >
                {report.unknown_blocks.map((ub) => (
                  <div key={`${ub.provider}/${ub.context}`} style={{ fontSize: 11 }}>
                    <div>
                      <strong>
                        {ub.provider}/{ub.context}
                      </strong>
                      : {ub.count}
                    </div>
                    {ub.sample_keys.length > 0 && (
                      <div style={{ color: "var(--ct-text-muted)", wordBreak: "break-word" }}>
                        {t("archiveDoctorKeysLabel")}{" "}
                        <code>{ub.sample_keys.join(", ")}</code>
                      </div>
                    )}
                  </div>
                ))}
              </div>
            </details>
          )}

          {c.unreferenced_media > 0 && (
            <details>
              <summary style={{ cursor: "pointer", color: "var(--ct-text-muted)" }}>
                {t("archiveDoctorUnrefMedia", { count: c.unreferenced_media })}
              </summary>
              <pre
                style={{
                  marginTop: 6,
                  maxHeight: 140,
                  overflowY: "auto",
                  fontSize: 11,
                  padding: 8,
                  borderRadius: 8,
                  background: "rgba(255,255,255,0.04)",
                }}
              >
                {unrefMedia.join("\n")}
              </pre>
            </details>
          )}

          {c.unreferenced_vendor > 0 && (
            <details>
              <summary style={{ cursor: "pointer", color: "var(--ct-text-muted)" }}>
                {t("archiveDoctorUnrefVendor", { count: c.unreferenced_vendor })}
              </summary>
              <pre
                style={{
                  marginTop: 6,
                  maxHeight: 140,
                  overflowY: "auto",
                  fontSize: 11,
                  padding: 8,
                  borderRadius: 8,
                  background: "rgba(255,255,255,0.04)",
                }}
              >
                {unrefVendor.join("\n")}
              </pre>
            </details>
          )}
        </div>
      )}
    </div>
  );
}

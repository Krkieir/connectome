import { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  ImageDown,
  Loader2,
  Square,
  X,
  XCircle,
} from "lucide-react";
import type { GeminiSyncProgress } from "../api/types";
import { useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";

function getSyncSteps(t: ReturnType<typeof useTranslator<typeof settingsDict.ru>>) {
  return [
    { key: "auth", label: t("syncStepAuth") },
    { key: "listing", label: t("syncStepListing") },
    { key: "syncing", label: t("syncStepSyncing") },
    { key: "myactivity", label: t("syncStepMyActivity") },
    { key: "indexing", label: t("syncStepIndexing") },
  ] as const;
}

function stepOrder(phase: string): number {
  switch (phase) {
    case "auth":
      return 0;
    case "listing":
      return 1;
    case "syncing":
      return 2;
    case "myactivity":
      return 3;
    case "indexing":
      return 4;
    case "done":
      return 5;
    default:
      return -1;
  }
}

function phaseTitle(
  progress: GeminiSyncProgress | null,
  t: ReturnType<typeof useTranslator<typeof settingsDict.ru>>,
): string {
  if (!progress) return t("syncPhaseStart");
  switch (progress.phase) {
    case "auth":
      return t("syncPhaseAuth");
    case "listing":
      return progress.current > 0
        ? t("syncPhaseListingCount", { count: progress.current })
        : t("syncPhaseListing");
    case "syncing":
      return t("syncPhaseSyncing");
    case "myactivity":
      return t("syncPhaseMyActivity");
    case "indexing":
      return t("syncPhaseIndexing");
    case "done":
      return t("syncPhaseDone");
    case "cancelled":
      return t("syncPhaseCancelled");
    case "error":
      return t("syncPhaseError");
    default:
      return progress.phase;
  }
}

function formatDuration(totalSec: number): string {
  const sec = Math.max(0, Math.floor(totalSec));
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  if (h > 0) {
    return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  }
  return `${m}:${String(s).padStart(2, "0")}`;
}

interface SyncTimerState {
  startedAt: number;
  finishedAt: number | null;
  phaseBase: {
    phase: string;
    startedAt: number;
    startCurrent: number;
  } | null;
}

const syncTimers = new Map<string, SyncTimerState>();

function isTerminalPhase(phase: string): boolean {
  return phase === "done" || phase === "cancelled" || phase === "error";
}

/**
 * Persists sync run start/finish timestamps and ETA baseline outside React component state,
 * so closing/reopening SourcesModal or unmounting SyncProgressPanel never resets the timer.
 */
export function recordSyncProgress(
  progress: GeminiSyncProgress,
  scope = "global",
  nowMs = Date.now(),
): SyncTimerState {
  const phase = progress.phase || "auth";
  const terminal = isTerminalPhase(phase);
  const existing = syncTimers.get(scope);

  if (terminal) {
    const next: SyncTimerState = existing
      ? {
          startedAt: existing.startedAt,
          finishedAt: existing.finishedAt ?? nowMs,
          phaseBase: existing.phaseBase,
        }
      : {
          startedAt: nowMs,
          finishedAt: nowMs,
          phaseBase: null,
        };
    syncTimers.set(scope, next);
    return next;
  }

  // Starting a fresh active run (either no timer yet, or previous run already finished).
  if (!existing || existing.finishedAt !== null) {
    const fresh: SyncTimerState = {
      startedAt: nowMs,
      finishedAt: null,
      phaseBase:
        phase === "syncing" || phase === "myactivity"
          ? { phase, startedAt: nowMs, startCurrent: progress.current ?? 0 }
          : null,
    };
    syncTimers.set(scope, fresh);
    return fresh;
  }

  let phaseBase = existing.phaseBase;
  if (phase === "syncing" || phase === "myactivity") {
    if (!phaseBase || phaseBase.phase !== phase) {
      phaseBase = {
        phase,
        startedAt: nowMs,
        startCurrent: progress.current ?? 0,
      };
    }
  } else {
    phaseBase = null;
  }

  const updated: SyncTimerState = {
    startedAt: existing.startedAt,
    finishedAt: null,
    phaseBase,
  };
  syncTimers.set(scope, updated);
  return updated;
}

export function clearSyncTimer(scope = "global"): void {
  syncTimers.delete(scope);
}

export function SyncProgressPanel({
  progress,
  syncing,
  scope = "global",
  compact = false,
  onCancel,
  onDismiss,
  onOpenSettings,
}: {
  progress: GeminiSyncProgress | null;
  syncing: boolean;
  scope?: string;
  compact?: boolean;
  onCancel?: () => void;
  onDismiss?: () => void;
  onOpenSettings?: () => void;
}) {
  const t = useTranslator(settingsDict);
  const syncSteps = getSyncSteps(t);
  const [now, setNow] = useState<number>(() => Date.now());
  const [, setTick] = useState(0);

  const phase = progress?.phase ?? "auth";
  const isTerminal = isTerminalPhase(phase);
  const isActive = syncing && !isTerminal;
  const hasProgress = Boolean(progress);

  // Sync module-level timer whenever progress/syncing changes.
  useEffect(() => {
    if (progress) {
      recordSyncProgress(progress, scope);
      setTick((t) => t + 1);
    } else if (syncing) {
      const existing = syncTimers.get(scope);
      if (!existing || existing.finishedAt !== null) {
        syncTimers.set(scope, {
          startedAt: Date.now(),
          finishedAt: null,
          phaseBase: null,
        });
        setTick((t) => t + 1);
      }
    } else {
      syncTimers.delete(scope);
    }
  }, [progress, syncing, scope]);

  useEffect(() => {
    if (!isActive) return undefined;
    setNow(Date.now());
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [isActive]);

  if (!progress && !syncing) return null;

  const timerState = syncTimers.get(scope) ?? (progress ? recordSyncProgress(progress, scope) : null);
  const startedAt = timerState?.startedAt ?? (hasProgress || syncing ? now : null);
  const effectiveNow = timerState?.finishedAt ?? now;
  const phaseBase = timerState?.phaseBase ?? null;

  const current = progress?.current ?? 0;
  const total = progress?.total ?? 0;
  const pct =
    phase === "done"
      ? 100
      : total > 0
        ? Math.min(100, Math.round((current / total) * 100))
        : 0;

  const elapsedSec = startedAt !== null ? Math.max(0, (effectiveNow - startedAt) / 1000) : 0;
  const phaseProcessed =
    phaseBase && phaseBase.phase === phase
      ? Math.max(0, current - phaseBase.startCurrent)
      : 0;
  const phaseElapsed =
    phaseBase && phaseBase.phase === phase
      ? Math.max(0, (effectiveNow - phaseBase.startedAt) / 1000)
      : 0;
  const etaSec =
    isActive &&
    (phase === "syncing" || phase === "myactivity") &&
    total > 0 &&
    phaseProcessed > 0 &&
    current < total &&
    phaseElapsed >= 2
      ? Math.round((phaseElapsed / phaseProcessed) * (total - current))
      : null;

  const activeStep = stepOrder(phase);

  return (
    <div className={`sync-progress-panel ${compact ? "compact" : ""} phase-${phase}`}>
      <div className="sync-progress-header">
        <div className="sync-progress-title-row">
          {phase === "done" ? (
            <CheckCircle2 size={15} className="sync-icon-ok" />
          ) : phase === "error" ? (
            <XCircle size={15} className="sync-icon-err" />
          ) : phase === "cancelled" ? (
            <AlertTriangle size={15} className="sync-icon-warn" />
          ) : (
            <Loader2 size={15} className="spin sync-icon-active" />
          )}
          <span className="sync-progress-title">{phaseTitle(progress, t)}</span>
          {progress?.provider && (
            <span className="sync-stat-badge" style={{ textTransform: "capitalize" }}>
              {progress.provider}
            </span>
          )}
          {total > 0 && (
            <span className="sync-progress-fraction">
              {current} / {total} ({pct}%)
            </span>
          )}
        </div>

        <div className="sync-progress-actions">
          {startedAt !== null && (
            <span className="sync-progress-time" title={t("syncTimeTitle")}>
              <Clock size={12} />
              <span>{formatDuration(elapsedSec)}</span>
              {etaSec !== null && <span>· ~{formatDuration(etaSec)}</span>}
            </span>
          )}
          {isActive && onCancel && (
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={onCancel}
              title={t("syncCancelTitle")}
            >
              <Square size={13} />
            </button>
          )}
          {!isActive && onDismiss && (
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={onDismiss}
              title={t("hide")}
            >
              <X size={14} />
            </button>
          )}
        </div>
      </div>

      {!compact && (
        <div className="sync-steps-bar" aria-label={t("syncStepsAria")}>
          {syncSteps.map((step, idx) => {
            const state =
              phase === "error" && activeStep === idx
                ? "error"
                : activeStep > idx || phase === "done"
                  ? "done"
                  : activeStep === idx
                    ? "active"
                    : "pending";
            return (
              <div key={step.key} className={`sync-step-pill ${state}`}>
                <span className="sync-step-dot" />
                <span>{step.label}</span>
              </div>
            );
          })}
        </div>
      )}

      {(total > 0 || phase === "done" || isActive) && (
        <div className="progress-bar-track">
          <div
            className={`progress-bar-fill ${isActive && total === 0 ? "indeterminate" : ""}`}
            style={{ width: total > 0 || phase === "done" ? `${pct}%` : "35%" }}
          />
        </div>
      )}

      <div className="sync-stats-row">
        {progress?.account_label && (
          <span className="sync-stat-badge" title={t("syncCurrentAccountTitle")}>
            {progress.account_label}
            {progress.account_index && progress.accounts_total
              ? ` (${progress.account_index}/${progress.accounts_total})`
              : ""}
          </span>
        )}
        <span className="sync-stat-badge ok">
          {t("syncStatNew", { count: progress?.imported ?? 0 })}
        </span>
        {(progress?.updated ?? 0) > 0 && (
          <span className="sync-stat-badge ok">
            {t("syncStatUpdated", { count: progress?.updated ?? 0 })}
          </span>
        )}
        {(progress?.unchanged ?? 0) > 0 && (
          <span className="sync-stat-badge">
            {t("syncStatUnchanged", { count: progress?.unchanged ?? 0 })}
          </span>
        )}
        <span className="sync-stat-badge media" title={t("syncStatImagesTitle")}>
          <ImageDown size={11} />
          <span>{t("syncStatImages", { count: progress?.media_downloaded ?? 0 })}</span>
        </span>
        <span className="sync-stat-badge">
          {t("syncStatSkipped", { count: progress?.skipped ?? 0 })}
        </span>
        <span className={`sync-stat-badge ${(progress?.errors ?? 0) > 0 ? "err" : ""}`}>
          {t("syncStatErrors", { count: progress?.errors ?? 0 })}
        </span>
        {progress?.chat_title && (
          <span className="sync-current-chat" title={progress.chat_title}>
            {progress.chat_title}
          </span>
        )}
      </div>

      {progress?.last_error && (
        <div className="gem-sync-last-err">
          <span>{progress.last_error}</span>
          {onOpenSettings &&
            /капч|429|сессия истекла|обновить вход/i.test(progress.last_error) && (
              <button
                type="button"
                className="btn-secondary"
                style={{ marginLeft: 8, padding: "3px 10px", fontSize: 12 }}
                onClick={onOpenSettings}
              >
                {t("syncOpenAccounts")}
              </button>
            )}
        </div>
      )}
    </div>
  );
}

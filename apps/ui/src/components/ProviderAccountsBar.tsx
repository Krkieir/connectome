import { useEffect, useState } from "react";
import { Check, Pencil, Trash2, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { ProviderAccountSummary } from "../api/types";
import { useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";

export function ProviderAccountsBar({
  client,
  provider,
  supportsToken,
  cookiePlaceholder,
  tokenPlaceholder,
  refreshKey,
  showAdd = false,
  onShowAddChange,
  onChanged,
  onError,
}: {
  client: ApiClient;
  provider: "chatgpt" | "deepseek" | "perplexity" | "grok";
  supportsToken?: boolean;
  cookiePlaceholder: string;
  tokenPlaceholder?: string;
  refreshKey?: string | number | null;
  showAdd?: boolean;
  onShowAddChange?: (open: boolean) => void;
  onChanged: () => void;
  onError?: (msg: string) => void;
}) {
  const t = useTranslator(settingsDict);
  const [accounts, setAccounts] = useState<ProviderAccountSummary[]>([]);
  const [newLabel, setNewLabel] = useState("");
  const [newCookie, setNewCookie] = useState("");
  const [newToken, setNewToken] = useState("");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editingLabel, setEditingLabel] = useState("");
  const [busy, setBusy] = useState(false);

  const load = async () => {
    try {
      const list = await client.listProviderAccounts(provider);
      setAccounts(list);
    } catch {
      // Ignore transient errors when backend is starting.
    }
  };

  useEffect(() => {
    void load();
  }, [client, provider, refreshKey]);

  const reportError = (err: unknown) => {
    const msg = err instanceof Error ? err.message : String(err);
    onError?.(msg);
  };

  const handleAdd = async () => {
    if (!newCookie.trim() && !newToken.trim()) return;
    setBusy(true);
    try {
      await client.upsertProviderAccount(provider, {
        account_id: "new",
        label: newLabel.trim() || undefined,
        cookie_header: newCookie.trim(),
        token: newToken.trim() || undefined,
        set_active: true,
      });
      setNewLabel("");
      setNewCookie("");
      setNewToken("");
      onShowAddChange?.(false);
      await load();
      onChanged();
    } catch (err) {
      reportError(err);
    } finally {
      setBusy(false);
    }
  };

  const handleActivate = async (accountId: string) => {
    setBusy(true);
    try {
      setAccounts(await client.activateProviderAccount(provider, accountId));
      onChanged();
    } catch (err) {
      reportError(err);
    } finally {
      setBusy(false);
    }
  };

  const handleRename = async (accountId: string) => {
    if (!editingLabel.trim()) return;
    setBusy(true);
    try {
      setAccounts(
        await client.renameProviderAccount(provider, accountId, editingLabel.trim()),
      );
      setEditingId(null);
      setEditingLabel("");
      onChanged();
    } catch (err) {
      reportError(err);
    } finally {
      setBusy(false);
    }
  };

  const handleRemove = async (accountId: string) => {
    setBusy(true);
    try {
      setAccounts(await client.removeProviderAccount(provider, accountId));
      onChanged();
    } catch (err) {
      reportError(err);
    } finally {
      setBusy(false);
    }
  };

  if (accounts.length === 0 && !showAdd) {
    return null;
  }

  return (
    <>
      {accounts.length > 0 && (
        <div className="gem-accounts-list">
          {accounts.map((acc) => {
            const isEditing = editingId === acc.id;
            return (
              <div
                key={acc.id}
                className={`gem-account-row ${acc.is_active ? "active" : ""}`}
              >
                {isEditing ? (
                  <>
                    <input
                      type="text"
                      className="gem-account-edit"
                      value={editingLabel}
                      onChange={(e) => setEditingLabel(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") void handleRename(acc.id);
                        if (e.key === "Escape") setEditingId(null);
                      }}
                      autoFocus
                    />
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      onClick={() => void handleRename(acc.id)}
                      disabled={busy}
                      title={t("save")}
                    >
                      <Check size={13} />
                    </button>
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      onClick={() => setEditingId(null)}
                      title={t("cancel")}
                    >
                      <X size={13} />
                    </button>
                  </>
                ) : (
                  <>
                    <button
                      type="button"
                      className="gem-account-select"
                      onClick={() => {
                        if (!acc.is_active) void handleActivate(acc.id);
                      }}
                      disabled={busy || acc.is_active}
                      title={acc.is_active ? t("multiAccActive") : t("multiAccSwitch")}
                    >
                      <Check
                        size={14}
                        className={acc.is_active ? "gem-status-ok" : undefined}
                        style={acc.is_active ? undefined : { opacity: 0.2 }}
                      />
                      <span className="gem-account-label">{acc.label}</span>
                      <span className="gem-account-meta">{acc.source}</span>
                    </button>
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      title={t("multiAccRename")}
                      onClick={() => {
                        setEditingId(acc.id);
                        setEditingLabel(acc.label);
                      }}
                      disabled={busy}
                    >
                      <Pencil size={13} />
                    </button>
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      title={t("multiAccRemove")}
                      onClick={() => void handleRemove(acc.id)}
                      disabled={busy}
                    >
                      <Trash2 size={13} />
                    </button>
                  </>
                )}
              </div>
            );
          })}
        </div>
      )}

      {showAdd && (
        <div className="manual-cookie-body">
          <input
            type="text"
            value={newLabel}
            onChange={(e) => setNewLabel(e.target.value)}
            placeholder={t("multiAccLabelPlaceholder")}
          />
          <textarea
            rows={2}
            value={newCookie}
            onChange={(e) => setNewCookie(e.target.value)}
            placeholder={cookiePlaceholder}
          />
          {supportsToken && (
            <textarea
              rows={2}
              value={newToken}
              onChange={(e) => setNewToken(e.target.value)}
              placeholder={tokenPlaceholder}
            />
          )}
          <div className="gemini-sync-buttons">
            <button
              type="button"
              className="btn-secondary"
              onClick={() => void handleAdd()}
              disabled={busy || (!newCookie.trim() && !newToken.trim())}
            >
              {t("multiAccSave")}
            </button>
            <button
              type="button"
              className="btn-secondary"
              onClick={() => onShowAddChange?.(false)}
              disabled={busy}
            >
              {t("multiAccCancel")}
            </button>
          </div>
        </div>
      )}
    </>
  );
}

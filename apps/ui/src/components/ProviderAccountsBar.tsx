import { useEffect, useState } from "react";
import { Check, Pencil, Plus, Trash2, X } from "lucide-react";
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
  onChanged,
  onError,
}: {
  client: ApiClient;
  provider: "chatgpt" | "deepseek" | "perplexity" | "grok";
  supportsToken?: boolean;
  cookiePlaceholder: string;
  tokenPlaceholder?: string;
  refreshKey?: string | number | null;
  onChanged: () => void;
  onError?: (msg: string) => void;
}) {
  const t = useTranslator(settingsDict);
  const [accounts, setAccounts] = useState<ProviderAccountSummary[]>([]);
  const [showAdd, setShowAdd] = useState(false);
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
      setShowAdd(false);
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

  return (
    <div
      style={{
        display: "flex",
        flexDirection: "column",
        gap: 6,
        margin: "6px 0",
      }}
    >
      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 8,
          fontSize: 12,
        }}
      >
        <span style={{ color: "var(--ct-text-muted)", fontWeight: 500 }}>
          {t("multiAccTitle", { count: accounts.length })}
        </span>
        <button
          type="button"
          className="btn-secondary"
          style={{ padding: "2px 8px", fontSize: 11.5 }}
          onClick={() => setShowAdd((v) => !v)}
          disabled={busy}
        >
          <Plus size={12} />
          <span>{t("multiAccAdd")}</span>
        </button>
      </div>

      {accounts.length > 0 && (
        <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
          {accounts.map((acc) => {
            const isEditing = editingId === acc.id;
            return (
              <div
                key={acc.id}
                style={{
                  display: "flex",
                  alignItems: "center",
                  gap: 6,
                  fontSize: 12,
                  padding: "4px 8px",
                  borderRadius: 6,
                  border: acc.is_active
                    ? "1px solid var(--ct-accent, rgba(99,102,241,0.5))"
                    : "1px solid var(--ct-border, rgba(255,255,255,0.08))",
                  background: acc.is_active ? "rgba(99,102,241,0.08)" : "transparent",
                }}
              >
                {isEditing ? (
                  <>
                    <input
                      type="text"
                      value={editingLabel}
                      onChange={(e) => setEditingLabel(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") void handleRename(acc.id);
                        if (e.key === "Escape") setEditingId(null);
                      }}
                      style={{ flex: 1, fontSize: 12, padding: "2px 6px" }}
                      autoFocus
                    />
                    <button
                      type="button"
                      className="btn-secondary"
                      style={{ padding: 3 }}
                      onClick={() => void handleRename(acc.id)}
                      disabled={busy}
                    >
                      <Check size={12} />
                    </button>
                    <button
                      type="button"
                      className="btn-secondary"
                      style={{ padding: 3 }}
                      onClick={() => setEditingId(null)}
                    >
                      <X size={12} />
                    </button>
                  </>
                ) : (
                  <>
                    <button
                      type="button"
                      onClick={() => {
                        if (!acc.is_active) void handleActivate(acc.id);
                      }}
                      disabled={busy || acc.is_active}
                      style={{
                        flex: 1,
                        textAlign: "left",
                        background: "transparent",
                        border: "none",
                        color: "inherit",
                        cursor: acc.is_active ? "default" : "pointer",
                        padding: 0,
                        display: "flex",
                        alignItems: "center",
                        gap: 6,
                        minWidth: 0,
                      }}
                      title={acc.is_active ? t("multiAccActive") : t("multiAccSwitch")}
                    >
                      <span
                        style={{
                          overflow: "hidden",
                          textOverflow: "ellipsis",
                          whiteSpace: "nowrap",
                          fontWeight: acc.is_active ? 600 : 400,
                        }}
                      >
                        {acc.label}
                      </span>
                      {acc.is_active && (
                        <span
                          style={{
                            fontSize: 10,
                            padding: "1px 5px",
                            borderRadius: 4,
                            background: "rgba(34,197,94,0.16)",
                            color: "var(--ct-ok, #22c55e)",
                          }}
                        >
                          {t("multiAccActive")}
                        </span>
                      )}
                    </button>
                    <button
                      type="button"
                      className="btn-secondary"
                      style={{ padding: 3 }}
                      title={t("multiAccRename")}
                      onClick={() => {
                        setEditingId(acc.id);
                        setEditingLabel(acc.label);
                      }}
                      disabled={busy}
                    >
                      <Pencil size={12} />
                    </button>
                    <button
                      type="button"
                      className="btn-secondary"
                      style={{ padding: 3 }}
                      title={t("multiAccRemove")}
                      onClick={() => void handleRemove(acc.id)}
                      disabled={busy}
                    >
                      <Trash2 size={12} />
                    </button>
                  </>
                )}
              </div>
            );
          })}
        </div>
      )}

      {showAdd && (
        <div className="manual-cookies-box">
          <input
            type="text"
            value={newLabel}
            onChange={(e) => setNewLabel(e.target.value)}
            placeholder={t("multiAccLabelPlaceholder")}
            style={{ width: "100%", fontSize: 12, padding: "5px 8px" }}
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
          <div className="manual-cookies-actions" style={{ display: "flex", gap: 6 }}>
            <button
              type="button"
              className="btn-primary"
              onClick={() => void handleAdd()}
              disabled={busy || (!newCookie.trim() && !newToken.trim())}
            >
              {t("multiAccSave")}
            </button>
            <button
              type="button"
              className="btn-secondary"
              onClick={() => setShowAdd(false)}
              disabled={busy}
            >
              {t("multiAccCancel")}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

import {
  type AccountOption,
  providerDisplayName,
} from "../utils/accounts";
import { useTranslator } from "../i18n";
import { projectsDict } from "../i18n/locales/projects";
import { Select } from "./Select";

interface AccountSelectProps {
  className?: string;
  value: string;
  onChange: (value: string) => void;
  targetProvider: string | null;
  connected: AccountOption[];
  historical: AccountOption[];
  showProviderPrefix?: boolean;
  title?: string;
}

export function AccountSelect({
  className = "gem-chip-select",
  value,
  onChange,
  targetProvider,
  connected,
  historical,
  showProviderPrefix = true,
  title,
}: AccountSelectProps) {
  const t = useTranslator(projectsDict);
  if (connected.length === 0 && historical.length === 0) {
    return null;
  }

  const resolvedTitle = title ?? t("accountSelectFilterTitle");
  const provTitle = targetProvider ? providerDisplayName(targetProvider) : "";
  const allLabel =
    showProviderPrefix && provTitle
      ? t("accountSelectAllProvider", {
          provider: provTitle,
        })
      : t("accountSelectAll");

  return (
    <Select
      className={className}
      value={value}
      onChange={onChange}
      title={resolvedTitle}
      aria-label={resolvedTitle}
    >
      <option value="">{allLabel}</option>
      {connected.length > 0 && (
        <optgroup label={t("accountSelectConnected")}>
          {connected.map((opt) => (
            <option key={`${opt.provider}:${opt.key}`} value={opt.key}>
              {!targetProvider ? `[${providerDisplayName(opt.provider)}] ` : ""}
              {opt.label}
              {opt.chatCount > 0 ? ` (${opt.chatCount})` : ""}
            </option>
          ))}
        </optgroup>
      )}
      {historical.length > 0 && (
        <optgroup label={t("accountSelectHistorical")}>
          {historical.map((opt) => (
            <option key={`${opt.provider}:${opt.key}`} value={opt.key}>
              {!targetProvider ? `[${providerDisplayName(opt.provider)}] ` : ""}
              {opt.label}
              {opt.chatCount > 0 ? ` (${opt.chatCount})` : ""}
            </option>
          ))}
        </optgroup>
      )}
    </Select>
  );
}

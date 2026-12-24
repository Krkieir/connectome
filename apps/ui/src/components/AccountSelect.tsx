import {
  type AccountOption,
  providerDisplayName,
} from "../utils/accounts";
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
  title = "Фильтр по аккаунту",
}: AccountSelectProps) {
  if (connected.length === 0 && historical.length === 0) {
    return null;
  }

  const provTitle = targetProvider ? providerDisplayName(targetProvider) : "";
  const allLabel =
    showProviderPrefix && provTitle
      ? `Аккаунт (${provTitle}): Все`
      : "Все аккаунты";

  return (
    <Select
      className={className}
      value={value}
      onChange={onChange}
      title={title}
      aria-label={title}
    >
      <option value="">{allLabel}</option>
      {connected.length > 0 && (
        <optgroup label="Подключённые">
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
        <optgroup label="Ранее подключённые (архив)">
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

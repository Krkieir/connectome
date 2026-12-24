import type { ProviderDescriptor } from "../api/types";
import {
  DEFAULT_PROVIDER_DESCRIPTORS,
  getFilterableProviderIds,
  getProviderLabel,
} from "../utils/providers";
import { Select } from "./Select";

interface ProviderSelectProps {
  className?: string;
  value: string;
  onChange: (value: string) => void;
  allValue?: string;
  allLabel?: string;
  availableProviders?: string[];
  descriptors?: ProviderDescriptor[];
  title?: string;
  ariaLabel?: string;
}

export function ProviderSelect({
  className = "gem-chip-select",
  value,
  onChange,
  allValue = "",
  allLabel = "Все провайдеры",
  availableProviders,
  descriptors = DEFAULT_PROVIDER_DESCRIPTORS,
  title = "Фильтр по провайдеру",
  ariaLabel = "Фильтр по провайдеру",
}: ProviderSelectProps) {
  const ids = getFilterableProviderIds(availableProviders, descriptors);

  return (
    <Select
      className={className}
      value={value}
      onChange={onChange}
      title={title}
      aria-label={ariaLabel}
    >
      <option value={allValue}>{allLabel}</option>
      {ids.map((id) => (
        <option key={id} value={id}>
          {getProviderLabel(id, descriptors)}
        </option>
      ))}
    </Select>
  );
}

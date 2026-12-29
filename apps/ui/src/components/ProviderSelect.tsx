import type { ProviderDescriptor } from "../api/types";
import { useTranslator } from "../i18n";
import { projectsDict } from "../i18n/locales/projects";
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
  allLabel,
  availableProviders,
  descriptors = DEFAULT_PROVIDER_DESCRIPTORS,
  title,
  ariaLabel,
}: ProviderSelectProps) {
  const t = useTranslator(projectsDict);
  const ids = getFilterableProviderIds(availableProviders, descriptors);
  const resolvedAllLabel = allLabel ?? t("providerSelectAll");
  const resolvedTitle = title ?? t("providerSelectFilterTitle");
  const resolvedAriaLabel = ariaLabel ?? t("providerSelectFilterTitle");

  return (
    <Select
      className={className}
      value={value}
      onChange={onChange}
      title={resolvedTitle}
      aria-label={resolvedAriaLabel}
    >
      <option value={allValue}>{resolvedAllLabel}</option>
      {ids.map((id) => (
        <option key={id} value={id}>
          {getProviderLabel(id, descriptors)}
        </option>
      ))}
    </Select>
  );
}

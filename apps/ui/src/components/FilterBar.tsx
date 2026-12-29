import { useMemo, type ReactNode } from "react";
import { X } from "lucide-react";
import type { ProjectSummary, TagCount } from "../api/types";
import { type AccountOption, accountsForProviderFilter } from "../utils/accounts";
import { useTranslator } from "../i18n";
import { coreDict } from "../i18n/locales/core";
import {
  type ArchiveFilter,
  EMPTY_FILTER,
  getPeriodLabels,
  isFilterActive,
  PERIOD_PRESETS,
  type PeriodPreset,
} from "../utils/archiveFilter";
import { AccountSelect } from "./AccountSelect";
import { ProviderSelect } from "./ProviderSelect";
import { Select } from "./Select";

interface FilterBarProps {
  filter: ArchiveFilter;
  onChange: (next: ArchiveFilter) => void;
  providers: string[];
  accountCatalog: AccountOption[];
  tags: TagCount[];
  projects: ProjectSummary[];
  children?: ReactNode;
}

/** The only set of archive filters in the app: archive views and search both use it. */
export function FilterBar({
  filter,
  onChange,
  providers,
  accountCatalog,
  tags,
  projects,
  children,
}: FilterBarProps) {
  const t = useTranslator(coreDict);
  const periodLabels = getPeriodLabels();
  const accounts = useMemo(
    () => accountsForProviderFilter(accountCatalog, filter.provider),
    [accountCatalog, filter.provider],
  );
  const cls = (on: boolean) => `ct-filter ${on ? "on" : ""}`;
  const set = (patch: Partial<ArchiveFilter>) => onChange({ ...filter, ...patch });

  return (
    <div className="ct-filter-bar" role="group" aria-label={t("filters")}>
      {projects.length > 0 && (
        <Select
          className={cls(Boolean(filter.project))}
          value={filter.project}
          onChange={(value) => set({ project: value })}
          aria-label={t("projectLabel")}
        >
          <option value="">{t("allProjects")}</option>
          {projects.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </Select>
      )}
      <Select
        className={cls(filter.period !== "all")}
        value={filter.period}
        onChange={(value) => set({ period: value as PeriodPreset })}
        aria-label={t("periodLabel")}
      >
        {PERIOD_PRESETS.map((p) => (
          <option key={p} value={p}>
            {periodLabels[p]}
          </option>
        ))}
      </Select>
      {providers.length > 1 && (
        <ProviderSelect
          className={cls(Boolean(filter.provider))}
          value={filter.provider}
          allLabel={t("allServices")}
          title={t("serviceLabel")}
          ariaLabel={t("serviceLabel")}
          availableProviders={providers}
          onChange={(provider) => set({ provider, account: "" })}
        />
      )}
      {accountCatalog.length > 1 && (
        <AccountSelect
          className={cls(Boolean(filter.account))}
          value={filter.account}
          onChange={(account) => {
            // Account keys are unique only within a provider.
            const owner = accountCatalog.find(
              (a) => a.key === account && (!filter.provider || a.provider === filter.provider),
            );
            set({ account, provider: owner?.provider ?? filter.provider });
          }}
          targetProvider={accounts.targetProvider}
          connected={accounts.connected}
          historical={accounts.historical}
          showProviderPrefix={false}
          title={t("accountLabel")}
        />
      )}
      {tags.length > 0 && (
        <Select
          className={cls(Boolean(filter.tag))}
          value={filter.tag}
          onChange={(value) => set({ tag: value })}
          aria-label={t("tagLabel")}
        >
          <option value="">{t("allTags")}</option>
          {tags.map((tItem) => (
            <option key={tItem.tag} value={tItem.tag}>
              #{tItem.tag} ({tItem.count})
            </option>
          ))}
        </Select>
      )}
      {children}
      {isFilterActive(filter) && (
        <button type="button" className="ct-filter-reset" onClick={() => onChange(EMPTY_FILTER)}>
          <X size={13} />
          {t("reset")}
        </button>
      )}
    </div>
  );
}

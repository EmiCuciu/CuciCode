import { useNav, type UsageTab } from '../../state/nav.ts';
import { UsageTips } from './UsageTips.tsx';
import { UsageView } from './UsageView.tsx';

const TABS: { id: UsageTab; label: string }[] = [
  { id: 'figures', label: 'Figures' },
  { id: 'tips', label: 'Tips' },
];

/** The Usage section: the subscription figures, and the tips that keep them low. */
export function UsageScreen() {
  const tab = useNav((state) => state.usageTab);
  const setTab = useNav((state) => state.setUsageTab);
  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <div role="tablist" className="flex gap-1 border-b border-line px-3 py-1">
        {TABS.map((entry) => (
          <button key={entry.id} type="button" role="tab" aria-selected={tab === entry.id} className={`rounded px-2 py-1 ${tab === entry.id ? 'bg-raised text-fg' : 'text-muted hover:text-fg'}`} onClick={() => setTab(entry.id)}>
            {entry.label}
          </button>
        ))}
      </div>
      <div className="flex min-h-0 flex-1">{tab === 'figures' ? <UsageView /> : <UsageTips />}</div>
    </div>
  );
}

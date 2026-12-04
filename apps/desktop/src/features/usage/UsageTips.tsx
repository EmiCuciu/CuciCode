import { useNav } from '../../state/nav.ts';
import { useToolkit } from '../toolkit/toolkitStore.ts';
import { USAGE_TIPS, type UsageTip } from './usageTips.ts';

function follow(target: NonNullable<UsageTip['action']>['target']): void {
  if (target === 'concepts') {
    useNav.getState().go('concepts');
    return;
  }
  useToolkit.getState().setTab(target === 'toolkit:mcp' ? 'mcp' : 'plugins');
  useNav.getState().go('toolkit');
}

/** Habits that keep token use low, each with a link to the place in the app where it is applied. */
export function UsageTips() {
  return (
    <section className="min-w-0 flex-1 overflow-y-auto p-4">
      <div className="mx-auto max-w-3xl">
        <h1 className="mb-1 text-base font-semibold">Usage tips</h1>
        <p className="mb-4 text-muted">How tokens are spent, and habits that make the same work cheaper.</p>
        <ol className="flex flex-col gap-3">
          {USAGE_TIPS.map((tip, index) => (
            <li key={tip.id} className="rounded border border-line bg-panel p-3">
              <h2 className="mb-1 font-semibold">
                <span className="mr-2 font-mono text-muted">{index + 1}.</span>
                {tip.title}
              </h2>
              <p className="leading-relaxed text-fg/90">{tip.body}</p>
              {tip.action && (
                <button type="button" className="mt-2 text-[12px] text-accent hover:underline" onClick={() => follow(tip.action?.target ?? 'concepts')}>
                  {tip.action.label}
                </button>
              )}
            </li>
          ))}
        </ol>
      </div>
    </section>
  );
}

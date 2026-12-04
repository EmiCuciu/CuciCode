import { useEffect } from 'react';
import { openUrl } from '@tauri-apps/plugin-opener';
import type { RunView } from '@cucicode/protocol';
import { isActive, pathKey } from './orchestrationLogic.ts';
import { useOrchestration } from './orchestrationStore.ts';

const NO_RUNS: Record<string, RunView> = {};

/** Each repo the project works in: its branch, uncommitted mark, the branch's open PR and whether a pipeline works there. */
export function RepoChips({ projectId }: { projectId: string }) {
  const status = useOrchestration((state) => state.projects[projectId]?.repoStatus ?? []);
  const prs = useOrchestration((state) => state.projects[projectId]?.prs);
  const runs = useOrchestration((state) => state.projects[projectId]?.runs ?? NO_RUNS);
  const loadHeader = useOrchestration((state) => state.loadHeader);

  useEffect(() => {
    const onFocus = (): void => void loadHeader(projectId);
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, [projectId, loadHeader]);

  if (status.length === 0) {
    return null;
  }
  const busy = (path: string): RunView | undefined => Object.values(runs).find((run) => isActive(run) && (run.repos ?? []).some((repo) => pathKey(repo) === pathKey(path)));
  return (
    <div className="flex flex-wrap items-center gap-1">
      {status.map((repo) => {
        const pr = prs?.items[pathKey(repo.path)] ?? null;
        const run = busy(repo.path);
        return (
          <span
            key={repo.path}
            title={[repo.path, run ? `${run.title} is working here` : null].filter(Boolean).join('\n')}
            className={`flex items-center gap-1 rounded border px-2 py-0.5 font-mono text-[11px] ${run ? 'border-accent' : 'border-line'}`}
          >
            {run && <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-accent" aria-label="a pipeline works here" />}
            <span className="text-muted">{repo.name}</span>
            <span>⎇ {repo.branch ?? '?'}</span>
            {repo.dirty && (
              <span className="text-warn" title="Uncommitted changes">
                ●
              </span>
            )}
            {pr && (
              <button
                type="button"
                className="rounded border border-ok/50 px-1 text-ok hover:bg-ok/10"
                title={`${pr.title}\ninto ${pr.destination} · ${pr.approvals} approval(s)${pr.others > 0 ? `\n+${pr.others} other open PR(s) from this branch` : ''}`}
                onClick={() => void openUrl(pr.url)}
              >
                PR #{pr.id}
                {pr.others > 0 ? ` +${pr.others}` : ''}
              </button>
            )}
          </span>
        );
      })}
      {prs?.error && (
        <span className="text-[11px] text-warn" title={prs.error}>
          PRs unavailable
        </span>
      )}
    </div>
  );
}

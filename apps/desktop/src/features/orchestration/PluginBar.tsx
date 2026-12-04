import { useState } from 'react';
import { useNav } from '../../state/nav.ts';
import { missingSecrets, notOnboarded, orderedCommands, workRepos } from './orchestrationLogic.ts';
import { useOrchestration } from './orchestrationStore.ts';
import { RepoChips } from './RepoChips.tsx';
import type { PluginCommand } from './types.ts';

const KIND_HINT: Record<PluginCommand['kind'], string> = {
  pipeline: 'Runs the plugin pipeline in its own chat, stage by stage, in plain code',
  skill: 'Sends the plugin skill to this chat',
  agent: 'Asks this chat to use the plugin agent',
  script: 'Runs the plugin script directly, without a model',
};

function Output({ projectId }: { projectId: string }) {
  const output = useOrchestration((state) => state.projects[projectId]?.output ?? null);
  const clear = useOrchestration((state) => state.clearOutput);
  if (!output) {
    return null;
  }
  const ok = output.result.exitCode === 0;
  return (
    <div className="mt-2 rounded border border-line bg-bg p-2">
      <div className="flex items-center gap-2 font-mono text-[11px]">
        <span className={ok ? 'text-ok' : 'text-bad'}>{ok ? 'done' : `failed (exit ${output.result.exitCode ?? '-'})`}</span>
        <span className="text-muted">{output.commandLabel}</span>
        <span className="flex-1" />
        <button type="button" className="text-muted hover:text-fg" onClick={() => clear(projectId)}>
          close
        </button>
      </div>
      <pre className="mt-1 max-h-60 overflow-auto font-mono text-[12px] whitespace-pre-wrap">{output.result.output || '(no output)'}</pre>
    </div>
  );
}

/** The team plugin's commands for the project, its onboarding offer and what still needs setting up. */
export function PluginBar({ projectId }: { projectId: string }) {
  const overview = useOrchestration((state) => state.projects[projectId]?.overview ?? null);
  const busy = useOrchestration((state) => state.projects[projectId]?.busy ?? null);
  const openForm = useOrchestration((state) => state.openForm);
  const runCommand = useOrchestration((state) => state.runCommand);
  const [expanded, setExpanded] = useState(true);
  if (!overview) {
    return null;
  }
  const commands = orderedCommands(overview.manifest.commands);
  const pending = notOnboarded(overview);
  const keys = missingSecrets(overview);
  const onboarding = overview.manifest.onboarding;
  const choose = (command: PluginCommand): void => {
    if (command.args.length > 0 || command.confirm || command.kind === 'pipeline' || (command.kind === 'script' && workRepos(overview).length > 1)) {
      openForm(projectId, command.kind === 'pipeline' ? { kind: 'pipeline', pipeline: command.target, repo: null, proposalId: null, given: {} } : { kind: 'command', command });
    } else {
      void runCommand(projectId, command, {}, null);
    }
  };
  return (
    <div className="border-b border-line px-3 py-2">
      <div className="flex flex-wrap items-center gap-1">
        <button type="button" aria-expanded={expanded} className="mr-1 font-mono text-[11px] text-muted hover:text-fg" title={overview.plugin.path} onClick={() => setExpanded(!expanded)}>
          {expanded ? '▾' : '▸'} {overview.plugin.name} {overview.plugin.version ?? ''} · mode {overview.mode}
        </button>
        {expanded &&
          commands.map((command) => (
            <button
              key={command.id}
              type="button"
              disabled={busy !== null}
              title={KIND_HINT[command.kind]}
              className={`rounded border px-2 py-0.5 text-[12px] disabled:opacity-40 ${command.kind === 'pipeline' ? 'border-accent/60 text-accent hover:bg-accent/10' : 'border-line hover:bg-raised'}`}
              onClick={() => choose(command)}
            >
              {command.label}
            </button>
          ))}
        {busy && <span className="font-mono text-[11px] text-muted">running {busy}…</span>}
      </div>
      {expanded && <RepoChips projectId={projectId} />}
      {expanded && onboarding && pending.length > 0 && (
        <div className="mt-2 flex flex-wrap items-center gap-2 rounded border border-warn/50 bg-warn/10 px-2 py-1 text-warn">
          <span>Not onboarded for the team plugin: {pending.map((repo) => repo.name).join(', ')}.</span>
          {pending.map((repo) => (
            <button key={repo.path} type="button" className="rounded border border-warn/60 px-2 py-0.5 hover:bg-warn/20" onClick={() => openForm(projectId, { kind: 'pipeline', pipeline: onboarding, repo: repo.path, proposalId: null, given: {} })}>
              Onboard {repo.name}
            </button>
          ))}
        </div>
      )}
      {expanded && keys.length > 0 && (
        <div className="mt-2 text-[12px] text-muted">
          Keys not set: {keys.join(', ')}.{' '}
          <button type="button" className="text-accent hover:underline" onClick={() => useNav.getState().go('settings')}>
            Settings → Team plugin
          </button>
        </div>
      )}
      {expanded && overview.manifest.problems.length + overview.catalog.problems.length > 0 && (
        <details className="mt-2 text-[12px] text-warn">
          <summary>The plugin has {overview.manifest.problems.length + overview.catalog.problems.length} problem(s)</summary>
          <ul className="ml-4 list-disc">
            {[...overview.manifest.problems, ...overview.catalog.problems].map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        </details>
      )}
      <Output projectId={projectId} />
    </div>
  );
}

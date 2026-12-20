import { useEffect, useMemo, useState } from 'react';
import type { PipelineInput } from '@cucicode/protocol';
import { orchestrationApi, settingsApi } from '../../bridge/tauri.ts';
import { useApp } from '../../state/store.ts';
import { modelOptions, pickFromKey, pickName, readPipelineModels, type ModelOption, type ModelPick } from '../defaults/modelPickLogic.ts';
import { SearchSelect } from '../defaults/SearchSelect.tsx';
import { useEscapeKey } from '../layout/useEscapeKey.ts';
import { commandFields, componentIds, filterPick, initialValues, missingRequired, parsePickGroups, pipelineFields, workRepos, type FormField } from './orchestrationLogic.ts';
import { useOrchestration } from './orchestrationStore.ts';
import type { ArgValues, PickGroup } from './types.ts';

const input = 'w-full rounded border border-line bg-bg px-2 py-1 outline-none focus:border-accent';

function PickList({ projectPath, source, onPick }: { projectPath: string; source: NonNullable<PipelineInput['pick']>; onPick: (value: string, fill: Record<string, string>) => void }) {
  const [groups, setGroups] = useState<PickGroup[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [tab, setTab] = useState(0);
  const [search, setSearch] = useState('');
  useEffect(() => {
    let cancelled = false;
    orchestrationApi
      .jsonScript(projectPath, source.script, source.args)
      .then((result) => {
        if (!cancelled) {
          setGroups(parsePickGroups(result.data));
          setError(result.error);
        }
      })
      .catch((reason: unknown) => !cancelled && setError(String(reason)))
      .finally(() => !cancelled && setLoading(false));
    return () => {
      cancelled = true;
    };
  }, [projectPath, source.script, source.args]);
  const visible = useMemo(() => filterPick(groups, search), [groups, search]);
  const current = visible[tab] ?? visible[0];
  return (
    <div className="mt-1 rounded border border-line">
      <div className="flex flex-wrap items-center gap-1 border-b border-line px-2 py-1">
        {visible.map((group, index) => (
          <button key={group.id} type="button" className={`rounded px-2 py-0.5 text-[12px] ${index === tab ? 'bg-raised text-fg' : 'text-muted hover:text-fg'}`} onClick={() => setTab(index)}>
            {group.label} ({group.items.length})
          </button>
        ))}
        <input value={search} placeholder="Search" aria-label="Search the list" className="ml-auto w-40 rounded border border-line bg-bg px-2 py-0.5 outline-none focus:border-accent" onChange={(event) => setSearch(event.target.value)} />
      </div>
      <div className="max-h-48 overflow-y-auto">
        {loading && <div className="p-2 text-muted">Loading…</div>}
        {!loading && error && <div className="p-2 text-warn">{error} You can still type a value.</div>}
        {!loading && current?.items.length === 0 && <div className="p-2 text-muted">Nothing here.</div>}
        {current?.items.map((item) => (
          <button key={item.value} type="button" className="block w-full px-2 py-1 text-left hover:bg-raised" onClick={() => onPick(item.value, item.fill)}>
            <span className="font-mono text-[12px]">{item.value}</span> <span>{item.label !== item.value ? item.label : ''}</span>
            {item.detail && <div className="text-[11px] text-muted">{item.detail}</div>}
          </button>
        ))}
      </div>
    </div>
  );
}

function Field({ field, value, components, pick, projectPath, onChange, onFill }: {
  field: FormField;
  value: string | boolean;
  components: string[];
  pick: PipelineInput['pick'];
  projectPath: string;
  onChange: (value: string | boolean) => void;
  onFill: (fill: Record<string, string>) => void;
}) {
  const id = `field-${field.name}`;
  const label = (
    <label htmlFor={id} className="mb-0.5 block">
      {field.label}
      {field.required && <span className="text-bad"> *</span>}
    </label>
  );
  if (field.type === 'toggle') {
    return (
      <label className="flex items-center gap-2">
        <input id={id} type="checkbox" checked={value === true} onChange={(event) => onChange(event.target.checked)} />
        {field.label}
      </label>
    );
  }
  if (field.type === 'component') {
    return (
      <div>
        {label}
        <select id={id} className={input} value={String(value)} onChange={(event) => onChange(event.target.value)}>
          <option value="">Choose a component</option>
          {components.map((component) => (
            <option key={component} value={component}>
              {component}
            </option>
          ))}
        </select>
        {components.length === 0 && <div className="text-[11px] text-muted">No components yet: onboard the repo so .claude/repo.json lists them.</div>}
      </div>
    );
  }
  return (
    <div>
      {label}
      {field.type === 'text' ? (
        <textarea id={id} rows={5} className={input} placeholder={field.placeholder} value={String(value)} onChange={(event) => onChange(event.target.value)} />
      ) : (
        <input id={id} className={input} placeholder={field.placeholder} value={String(value)} onChange={(event) => onChange(event.target.value)} />
      )}
      {field.type === 'pick' && pick && (
        <PickList
          projectPath={projectPath}
          source={pick}
          onPick={(picked, fill) => {
            onChange(picked);
            onFill(fill);
          }}
        />
      )}
    </div>
  );
}

/** Asks for a command's arguments or a pipeline's inputs, and its confirmation, before anything runs; Cancel, Escape or a click outside closes it. */
export function CommandForm() {
  const pending = useOrchestration((state) => state.form);
  const overview = useOrchestration((state) => (pending ? (state.projects[pending.projectId]?.overview ?? null) : null));
  const close = useOrchestration((state) => state.closeForm);
  const projectPath = useApp((state) => state.projects.find((project) => project.id === pending?.projectId)?.path ?? '');
  const form = pending?.form ?? null;
  const pipeline = form?.kind === 'pipeline' ? (overview?.catalog.pipelines.find((item) => item.name === form.pipeline) ?? null) : null;
  const fields = useMemo(() => (form?.kind === 'command' ? commandFields(form.command) : pipeline ? pipelineFields(pipeline) : []), [form, pipeline]);
  const [values, setValues] = useState<ArgValues>({});
  const [repo, setRepo] = useState<string>('');
  const [problem, setProblem] = useState<string | null>(null);
  const [modelKey, setModelKey] = useState('');
  const [models, setModels] = useState<{ options: ModelOption[]; pipelines: Record<string, ModelPick> }>({ options: modelOptions({}), pipelines: {} });
  useEscapeKey(close, pending !== null);

  useEffect(() => {
    if (pending === null) {
      return;
    }
    let cancelled = false;
    settingsApi
      .getUser()
      .then((user) => !cancelled && setModels({ options: modelOptions(user), pipelines: readPipelineModels(user) }))
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [pending]);

  useEffect(() => {
    setValues(initialValues(fields, form?.kind === 'pipeline' ? form.given : {}));
    const repos = workRepos(overview);
    const firstPending = repos.find((item) => !item.onboarded) ?? repos[0];
    const onboarding = form?.kind === 'pipeline' && overview?.manifest.onboarding === form.pipeline;
    setRepo(form?.kind === 'pipeline' && form.repo ? form.repo : onboarding && repos.length > 1 ? (firstPending?.path ?? '') : '');
    setProblem(null);
    setModelKey('');
  }, [fields, form, overview]);

  if (!pending || !form || !overview) {
    return null;
  }
  const projectId = pending.projectId;
  const title = form.kind === 'command' ? form.command.label : (pipeline?.title ?? form.pipeline);
  const confirmText = form.kind === 'command' ? form.command.confirm : null;
  const repos = workRepos(overview);
  const scriptRepos = form.kind === 'command' && form.command.kind === 'script' && repos.length > 1;
  const singleRepo = form.kind === 'pipeline' && overview.manifest.onboarding === form.pipeline && repos.length > 1;
  const pipelineModel = form.kind === 'pipeline' ? (models.pipelines[form.pipeline] ?? null) : null;
  const submit = (): void => {
    const missing = missingRequired(fields, values);
    if (missing) {
      setProblem(`${missing} is required.`);
      return;
    }
    const state = useOrchestration.getState();
    const model = pickFromKey(modelKey);
    close();
    if (form.kind === 'command') {
      void state.runCommand(projectId, form.command, values, repo || null);
    } else if (form.proposalId) {
      void state.respondProposal(form.proposalId, true, values, model);
    } else {
      void state.startPipeline(projectId, form.pipeline, values, repo || null, model);
    }
  };

  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/50" role="dialog" aria-modal="true" aria-labelledby="command-form-title" onMouseDown={(event) => event.target === event.currentTarget && close()}>
      <form
        className="max-h-[85vh] w-[36rem] max-w-[95vw] overflow-y-auto rounded border border-line bg-panel p-4 shadow-xl"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <h2 id="command-form-title" className="font-semibold">
          {title}
        </h2>
        {form.kind === 'pipeline' && (form.alternatives?.length ?? 0) > 1 && (
          <div className="mb-2">
            <label htmlFor="command-pipeline" className="mb-0.5 block">
              Pipeline
            </label>
            <select
              id="command-pipeline"
              className={input}
              value={form.pipeline}
              onChange={(event) => useOrchestration.getState().openForm(projectId, { ...form, pipeline: event.target.value })}
            >
              {(form.alternatives ?? []).map((name) => (
                <option key={name} value={name}>
                  {overview.catalog.pipelines.find((item) => item.name === name)?.title ?? name}
                </option>
              ))}
            </select>
          </div>
        )}
        {pipeline?.description && <p className="mb-2 text-muted">{pipeline.description}</p>}
        {form.kind === 'command' && <p className="mb-2 font-mono text-[11px] text-muted">{form.command.kind} · {form.command.target}</p>}
        {pipeline && <p className="mb-2 font-mono text-[11px] text-muted">stages: {pipeline.stages.join(' → ')}</p>}
        {form.kind === 'pipeline' && !pipeline && <p className="text-bad">The plugin has no pipeline "{form.pipeline}".</p>}
        <div className="flex flex-col gap-3">
          {fields.map((field) => (
            <Field
              key={field.name}
              field={field}
              value={values[field.name] ?? ''}
              components={componentIds(overview)}
              pick={pipeline?.inputs.find((item) => item.name === field.name)?.pick ?? null}
              projectPath={projectPath}
              onChange={(value) => setValues((current) => ({ ...current, [field.name]: value }))}
              onFill={(fill) => setValues((current) => ({ ...current, ...fill }))}
            />
          ))}
          {form.kind === 'pipeline' && (
            <div>
              <label htmlFor="command-model" className="mb-0.5 block">
                Model
              </label>
              <SearchSelect
                id="command-model"
                label="Model"
                className={`${input} w-full`}
                value={modelKey}
                options={[
                  { value: '', label: `As set for this pipeline: ${pipelineModel ? pickName(models.options, pipelineModel) : "each stage's own model"}` },
                  ...models.options.map((entry) => ({ value: entry.key, label: entry.name })),
                ]}
                onChange={setModelKey}
              />
            </div>
          )}
          {(scriptRepos || singleRepo) && (
            <div>
              <label htmlFor="command-repo" className="mb-0.5 block">
                Repo
              </label>
              <select id="command-repo" className={input} value={repo} onChange={(event) => setRepo(event.target.value)}>
                {!singleRepo && <option value="">The first repo</option>}
                {repos.map((item) => (
                  <option key={item.path} value={item.path}>
                    {item.name}
                    {item.onboarded ? '' : ' (not onboarded)'}
                  </option>
                ))}
              </select>
            </div>
          )}
          {confirmText && <p className="rounded border border-warn/50 bg-warn/10 p-2 text-warn">{confirmText}</p>}
          {problem && <p className="text-bad">{problem}</p>}
        </div>
        <div className="mt-4 flex justify-end gap-2">
          <button type="button" className="rounded border border-line px-3 py-1 hover:bg-raised" onClick={close}>
            Cancel
          </button>
          <button type="submit" disabled={form.kind === 'pipeline' && !pipeline} className="rounded bg-accent/20 px-3 py-1 text-accent hover:bg-accent/30 disabled:opacity-40">
            {form.kind === 'pipeline' ? 'Start pipeline' : confirmText ? 'Yes, run it' : 'Run'}
          </button>
        </div>
      </form>
    </div>
  );
}

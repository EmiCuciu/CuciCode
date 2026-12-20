/**
 * Settings → CuciCode app → Defaults: the model new chats start with, Claude Code, OpenCode and NVIDIA NIM in one
 * list, and the model each pipeline of the active project's plugin runs with.
 */
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { settingsApi } from '../../bridge/tauri.ts';
import { useApp } from '../../state/store.ts';
import { useOrchestration } from '../orchestration/orchestrationStore.ts';
import { SearchSelect } from './SearchSelect.tsx';
import { useAppSettings } from '../settings/appSettingsStore.ts';
import {
  CHAT_DEFAULT_SECTION,
  CLAUDE_PROVIDER,
  PIPELINE_MODELS_SECTION,
  listedPipelines,
  modelOptions,
  optionsWith,
  pickFromKey,
  pickKey,
  readChatDefault,
  readPipelineModels,
  shownDefault,
  withPipelineModel,
  type ModelOption,
  type ModelPick,
} from './modelPickLogic.ts';

const input = 'rounded border border-line bg-bg px-2 py-1 outline-none focus:border-accent';
const CLAUDE_MODEL_SETTING = 'model';
const DEFAULTS_NOTE =
  "What a new chat starts with. A Claude model is stored in Claude Code's user settings, so Claude Code and CuciCode Native see it too. An OpenCode or NVIDIA NIM model is kept in CuciCode's settings and starts new chats in OpenCode, unless the project already picked a provider in its chat. The free OpenCode models are the ones the last OpenCode chat listed.";
const PIPELINES_NOTE =
  "The provider and model every agent stage of a pipeline runs with, in every project: a strong model to ship a ticket, a lighter one to review a pull request. The start form can pick another model for one run. Unset, each stage uses its own model on the project's chat provider.";
const NO_PIPELINES = "Open a project whose plugin has pipelines to set their models.";
const CHAT_UNSET = "Claude Code's choice";
const PIPELINE_UNSET = "The plugin's and the project's choice";

function Card({ title, note, children }: { title: string; note: string; children: ReactNode }) {
  return (
    <section className="mb-4 rounded border border-line p-3">
      <h3 className="font-semibold">{title}</h3>
      <p className="mb-2 text-muted">{note}</p>
      {children}
    </section>
  );
}

function ModelSelect({ id, value, options, unset, onChange }: { id: string; value: ModelPick | null; options: readonly ModelOption[]; unset: string; onChange: (pick: ModelPick | null) => void }) {
  const listed = optionsWith(options, value);
  return (
    <SearchSelect
      id={id}
      label="Model"
      className={`${input} w-80`}
      value={value ? pickKey(value) : ''}
      options={[{ value: '', label: unset }, ...listed.map((entry) => ({ value: entry.key, label: entry.name }))]}
      onChange={(key) => onChange(pickFromKey(key))}
    />
  );
}

export function DefaultsCard() {
  const raw = useAppSettings((state) => state.raw);
  const saveSection = useAppSettings((state) => state.saveSection);
  const activeProjectId = useApp((state) => state.activeProjectId);
  const pluginPipelines = useOrchestration((state) => (activeProjectId ? state.projects[activeProjectId]?.overview?.catalog.pipelines : undefined));
  const [fresh, setFresh] = useState<Record<string, unknown>>({});
  const [claudeModel, setClaudeModel] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    settingsApi
      .getUser()
      .then((user) => !cancelled && setFresh(user))
      .catch(() => undefined);
    settingsApi
      .resolveClaude(null)
      .then((resolved) => {
        const model = resolved.find((setting) => setting.key === CLAUDE_MODEL_SETTING)?.value;
        if (!cancelled) {
          setClaudeModel(typeof model === 'string' && model.length > 0 ? model : null);
        }
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, []);

  const options = useMemo(() => modelOptions({ ...raw, ...fresh }), [fresh, raw]);
  const chatDefault = readChatDefault(raw);
  const pipelineModels = readPipelineModels(raw);
  const pipelines = listedPipelines(pluginPipelines ?? [], pipelineModels);

  const setChatModel = async (pick: ModelPick | null): Promise<void> => {
    if (pick?.provider === CLAUDE_PROVIDER || pick === null) {
      const model = pick?.model ?? null;
      await settingsApi.setValue('user', null, CLAUDE_MODEL_SETTING, model);
      setClaudeModel(model);
      await saveSection(CHAT_DEFAULT_SECTION, null);
      return;
    }
    await saveSection(CHAT_DEFAULT_SECTION, pick);
  };

  return (
    <>
      <Card title="Defaults" note={DEFAULTS_NOTE}>
        <label className="mt-2 flex items-center gap-3">
          <span className="w-56 shrink-0">Model</span>
          <ModelSelect id="defaults-model" value={shownDefault(chatDefault, claudeModel)} options={options} unset={CHAT_UNSET} onChange={(pick) => void setChatModel(pick)} />
        </label>
      </Card>
      <Card title="Pipeline models" note={PIPELINES_NOTE}>
        {pipelines.length === 0 && <p className="text-muted">{NO_PIPELINES}</p>}
        {pipelines.map((pipeline) => (
          <label key={pipeline.name} className="mt-2 flex items-center gap-3">
            <span className="w-56 shrink-0 truncate" title={pipeline.name}>
              {pipeline.title}
            </span>
            <ModelSelect
              id={`pipeline-model-${pipeline.name}`}
              value={pipelineModels[pipeline.name] ?? null}
              options={options}
              unset={PIPELINE_UNSET}
              onChange={(pick) => void saveSection(PIPELINE_MODELS_SECTION, withPipelineModel(pipelineModels, pipeline.name, pick))}
            />
          </label>
        ))}
      </Card>
    </>
  );
}

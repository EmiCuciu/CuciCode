import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..', '..', '..');
const load = (file) => import(pathToFileURL(join(root, 'sidecar', 'src', 'orchestration', file)).href);
const { PipelineEngine } = await load('engine.ts');
const { parsePipeline } = await load('pipelineDef.ts');

const scenario = JSON.parse(readFileSync(join(here, 'scenario.json'), 'utf8'));
const repos = scenario.repos.map((repo) => ({
  path: repo.path,
  name: repo.name,
  components: repo.components,
  branches: { base: repo.base, protected: repo.protected, hotfixBase: repo.hotfixBase, naming: null },
  sections: repo.sections,
}));

const TIME_FIELDS = new Set(['createdAt', 'updatedAt', 'endedAt', 'ms']);
const normalize = (value, runId) => {
  if (Array.isArray(value)) {
    return value.map((item) => normalize(item, runId));
  }
  if (value && typeof value === 'object') {
    return Object.fromEntries(
      Object.entries(value)
        .filter(([, item]) => item !== undefined)
        .map(([key, item]) => [key, key === 'id' && item === runId ? 'RUN' : TIME_FIELDS.has(key) && typeof item === 'number' ? 0 : normalize(item, runId)]),
    );
  }
  return value;
};

const settle = async () => {
  for (let index = 0; index < 100; index += 1) {
    await new Promise((done) => setImmediate(done));
  }
};

const results = [];
for (const item of scenario.scenarios) {
  const scripts = { ...scenario.scripts, ...item.scripts };
  const views = [];
  const executors = {
    pluginName: 'kit',
    tempDir: '/tmp',
    repos: async (scope) => repos.filter((repo) => scope.includes(repo.path)),
    script: async (request) => scripts[request.script] ?? { output: 'ok', exitCode: 0 },
    agent: async (request) => scenario.agents[request.agent] ?? { ok: true, report: '', result: null },
    ensureBranch: async () => {},
    changedFiles: async () => ['src/a.ts'],
    fileDiff: async () => '@@ -1,3 +1,4 @@\n a\n b\n+c\n d\n',
    exists: () => true,
    writeSummary: () => '/tmp/summary.md',
    writeFile: (_id, name) => `/tmp/${name}`,
  };
  const engine = new PipelineEngine(() => executors, () => {}, (view) => views.push(view), () => {});
  engine.setDefs([parsePipeline(scenario.pipeline)]);
  const run = engine.start({ pipeline: scenario.pipeline.name, projectPath: '/w', chatId: 'c', inputs: scenario.inputs, scope: scenario.repos.map((repo) => repo.path), mode: 'normal' });
  const seen = [];
  for (const step of item.steps) {
    if (step === 'settle') {
      await settle();
      seen.push(normalize(JSON.parse(JSON.stringify(views.at(-1))), run.id));
    } else {
      engine.answer(run.id, step.answer);
    }
  }
  results.push({ name: item.name, views: seen });
}

writeFileSync(join(here, 'snapshot.json'), `${JSON.stringify(results, null, 2)}\n`);

/**
 * Runs the tests of a component (ARG_COMPONENT, from `.claude/repo.json`), or of the repo. TEST_COMMAND, when set,
 * is used as is; otherwise the command comes from the stack. A failing test exits 1 so the pipeline can start a fix
 * round with this output; a missing tool exits 3 (this machine, not the code).
 */
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { UNAVAILABLE_EXIT, arg, repoFile, setting } from './lib.mjs';

const OUTPUT_TAIL = 12000;
const NOT_FOUND_EXITS = [127, 9009];

const repo = process.cwd();
const component = (repoFile(repo)?.components ?? []).find((entry) => entry.id === arg('component'));
const folder = join(repo, component?.path ?? '.');

function packageTestScript() {
  try {
    return Boolean(JSON.parse(readFileSync(join(folder, 'package.json'), 'utf8')).scripts?.test);
  } catch {
    return false;
  }
}

function detected() {
  const has = (file) => existsSync(join(folder, file));
  if (has('Cargo.toml')) return 'cargo test';
  if (has('package.json')) return packageTestScript() ? 'npm test' : '';
  if (has('pyproject.toml') || has('pytest.ini') || has('requirements.txt')) return 'python -m pytest';
  if (has('pom.xml')) return has('mvnw') ? './mvnw -q test' : 'mvn -q test';
  if (has('build.gradle') || has('build.gradle.kts')) return has('gradlew') ? './gradlew test' : 'gradle test';
  if (has('go.mod')) return 'go test ./...';
  if (has('pubspec.yaml')) return 'flutter test';
  return '';
}

const command = setting('TEST_COMMAND') || detected();
if (!command) {
  console.log(`No tests found in ${component?.id ?? 'the repo'}: set "Test command" in Settings → Personal projects to run them.`);
  process.exit(0);
}
console.log(`$ ${command}`);
const result = spawnSync(command, { cwd: folder, shell: true, encoding: 'utf8', windowsHide: true, maxBuffer: 64 * 1024 * 1024 });
const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;
console.log(output.slice(-OUTPUT_TAIL));
if (result.error || NOT_FOUND_EXITS.includes(result.status)) {
  console.log(`The test command could not start on this machine: ${result.error?.message ?? command}`);
  process.exit(UNAVAILABLE_EXIT);
}
process.exit(result.status === 0 ? 0 : 1);

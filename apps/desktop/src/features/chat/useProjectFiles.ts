import { useEffect, useState } from 'react';
import { projectsApi } from '../../bridge/tauri.ts';

export const FILES_REFRESH_MS = 60_000;

const cache = new Map<string, { files: string[]; at: number }>();
const loading = new Map<string, Promise<string[]>>();

function load(projectPath: string): Promise<string[]> {
  const pending = loading.get(projectPath);
  if (pending) {
    return pending;
  }
  const request = projectsApi
    .files(projectPath)
    .then((files) => {
      cache.set(projectPath, { files, at: Date.now() });
      return files;
    })
    .finally(() => loading.delete(projectPath));
  loading.set(projectPath, request);
  return request;
}

/** The project's files for the `@` picker, loaded when first needed and refreshed when older than FILES_REFRESH_MS. */
export function useProjectFiles(projectPath: string | null, needed: boolean): string[] | null {
  const [files, setFiles] = useState<string[] | null>(() => (projectPath ? (cache.get(projectPath)?.files ?? null) : null));

  useEffect(() => {
    if (!projectPath || !needed) {
      return;
    }
    const cached = cache.get(projectPath);
    if (cached) {
      setFiles(cached.files);
      if (Date.now() - cached.at < FILES_REFRESH_MS) {
        return;
      }
    }
    let current = true;
    load(projectPath)
      .then((loaded) => current && setFiles(loaded))
      .catch(() => current && setFiles((previous) => previous ?? []));
    return () => {
      current = false;
    };
  }, [projectPath, needed]);

  return files;
}

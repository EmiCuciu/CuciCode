import { beforeEach, describe, expect, it, vi } from 'vitest';

const calls: string[] = [];
let openGate: Promise<void> = Promise.resolve();

vi.mock('../bridge/tauri.ts', () => ({
  sidecar: vi.fn(async (method: string) => {
    calls.push(method);
    if (method === 'chat.open') {
      await openGate;
    }
    return null;
  }),
  projectsApi: {},
  settingsApi: {},
}));

const { useApp } = await import('./store.ts');
const PROJECT = { id: 'p1', name: 'p1', path: 'C:/p1' };

describe('session prewarm', () => {
  beforeEach(() => {
    calls.length = 0;
    openGate = Promise.resolve();
    useApp.setState({ projects: [PROJECT as never], activeProjectId: 'p1', chats: {} });
  });

  it('opens the session before the first message and only once', async () => {
    let release = (): void => undefined;
    openGate = new Promise((resolve) => (release = resolve));
    const warming = useApp.getState().prewarm('p1');
    const sending = useApp.getState().send('p1', 'hi', [], false);
    release();
    await Promise.all([warming, sending]);
    expect(calls).toEqual(['chat.open', 'chat.send']);
  });

  it('closes a prewarmed session nobody used when the project is left', async () => {
    await useApp.getState().prewarm('p1');
    await useApp.getState().releasePrewarm('p1');
    expect(calls).toEqual(['chat.open', 'chat.close']);
    expect(useApp.getState().chats.p1?.open).toBe(false);
  });

  it('keeps a prewarmed session once a message was sent', async () => {
    await useApp.getState().prewarm('p1');
    await useApp.getState().send('p1', 'hi', [], false);
    await useApp.getState().releasePrewarm('p1');
    expect(calls).toEqual(['chat.open', 'chat.send']);
  });
});

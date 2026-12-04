import { useEffect } from 'react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { useLayout } from '../../state/layout.ts';

const ZOOM_IN_KEYS = new Set(['=', '+']);

/** Applies the saved zoom to the window and handles Ctrl/Cmd with +, - and 0. */
export function useZoom(desktop: boolean): void {
  const zoom = useLayout((state) => state.zoom);

  useEffect(() => {
    if (desktop) {
      getCurrentWebview()
        .setZoom(zoom)
        .catch(() => undefined);
    } else {
      document.documentElement.style.zoom = String(zoom);
    }
  }, [desktop, zoom]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent): void => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey) {
        return;
      }
      const { zoomBy, resetZoom } = useLayout.getState();
      if (ZOOM_IN_KEYS.has(event.key)) {
        event.preventDefault();
        zoomBy(1);
      } else if (event.key === '-') {
        event.preventDefault();
        zoomBy(-1);
      } else if (event.key === '0') {
        event.preventDefault();
        resetZoom();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);
}

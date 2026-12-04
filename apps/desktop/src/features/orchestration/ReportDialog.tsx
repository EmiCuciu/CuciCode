import { useEffect } from 'react';
import { Markdown } from '../chat/Markdown.tsx';

/** A stage's whole report in a large view over the app, closed with its button, Escape or a click outside. */
export function ReportDialog({ title, report, onExport, onClose }: { title: string; report: string; onExport: () => void; onClose: () => void }) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent): void => {
      if (event.key === 'Escape') {
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);
  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/50" role="dialog" aria-modal="true" aria-labelledby="report-dialog-title" onClick={onClose}>
      <div className="flex h-[85vh] w-[60rem] max-w-[95vw] flex-col rounded border border-line bg-panel shadow-xl" onClick={(event) => event.stopPropagation()}>
        <div className="flex items-center gap-2 border-b border-line px-4 py-2">
          <h2 id="report-dialog-title" className="flex-1 truncate font-semibold">{title}</h2>
          <button type="button" className="rounded px-3 py-1 text-[12px] text-muted hover:bg-bg hover:text-fg" onClick={onExport}>Export (.md)</button>
          <button type="button" className="rounded px-3 py-1 text-[12px] text-muted hover:bg-bg hover:text-fg" onClick={onClose}>Close</button>
        </div>
        <div className="flex-1 overflow-y-auto p-4 select-text">
          <Markdown text={report} />
        </div>
      </div>
    </div>
  );
}

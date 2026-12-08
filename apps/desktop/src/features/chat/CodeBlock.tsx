import { useEffect, useRef, useState, type ReactNode } from 'react';
import { codeLanguage, COPIED_FEEDBACK_MS } from './codeBlock.ts';

/** A fenced code block: language label, a Copy button in its top-right corner and the highlighted code. */
export function CodeBlock({ className, text, children }: { className: string | undefined; text: string; children: ReactNode }) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (timer.current) {
        clearTimeout(timer.current);
      }
    },
    [],
  );
  const copy = async (): Promise<void> => {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    if (timer.current) {
      clearTimeout(timer.current);
    }
    timer.current = setTimeout(() => setCopied(false), COPIED_FEEDBACK_MS);
  };
  const language = codeLanguage(className);
  return (
    <div className="group my-2 overflow-hidden rounded-md border border-line bg-code">
      <div className="flex items-center justify-between border-b border-line bg-code-header px-3 py-1 font-mono text-[11px] text-muted">
        <span>{language ?? 'text'}</span>
        <button type="button" className="rounded px-2 py-0.5 hover:bg-code hover:text-fg" aria-label={copied ? 'Copied' : 'Copy code'} onClick={() => void copy().catch(() => undefined)}>
          {copied ? '✓ Copied' : 'Copy'}
        </button>
      </div>
      <pre className="overflow-x-auto p-3 font-mono text-code-fg text-[12px] leading-relaxed [&_code]:bg-transparent [&_code]:p-0">{children}</pre>
    </div>
  );
}

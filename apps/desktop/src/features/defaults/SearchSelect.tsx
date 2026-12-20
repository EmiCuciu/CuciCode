import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type Ref } from 'react';
import { createPortal } from 'react-dom';
import { filterOptions, labelOf, moveIndex, type SelectOption } from './searchSelectLogic.ts';

const POPUP_WIDTH = 448;
const POPUP_MAX_HEIGHT = 340;
const VIEWPORT_MARGIN = 8;
const POPUP_GAP = 4;
const SEARCH_PLACEHOLDER = 'Search models';
const NO_MATCH = 'No model matches';
const CHEVRON = '▾';
const NO_SELECTION = 'Select';

interface Placement {
  left: number;
  width: number;
  maxHeight: number;
  top?: number;
  bottom?: number;
}

function placementFor(trigger: HTMLElement): Placement {
  const rect = trigger.getBoundingClientRect();
  const width = Math.min(Math.max(rect.width, POPUP_WIDTH), window.innerWidth - 2 * VIEWPORT_MARGIN);
  const left = Math.min(Math.max(rect.left, VIEWPORT_MARGIN), window.innerWidth - width - VIEWPORT_MARGIN);
  const below = window.innerHeight - rect.bottom - VIEWPORT_MARGIN - POPUP_GAP;
  const above = rect.top - VIEWPORT_MARGIN - POPUP_GAP;
  if (below >= Math.min(POPUP_MAX_HEIGHT, above) || below >= above) {
    return { left, width, maxHeight: Math.min(POPUP_MAX_HEIGHT, below), top: rect.bottom + POPUP_GAP };
  }
  return { left, width, maxHeight: Math.min(POPUP_MAX_HEIGHT, above), bottom: window.innerHeight - rect.top + POPUP_GAP };
}

interface SearchSelectProps {
  id?: string;
  label: string;
  title?: string;
  value: string;
  options: readonly SelectOption[];
  onChange: (value: string) => void;
  className: string;
  triggerRef?: Ref<HTMLButtonElement>;
}

/** A select with a search box: the popup lists the options that hold every word typed, and Enter picks the highlighted one. */
export function SearchSelect({ id, label, title, value, options, onChange, className, triggerRef }: SearchSelectProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const [placement, setPlacement] = useState<Placement | null>(null);
  const button = useRef<HTMLButtonElement | null>(null);
  const popup = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const matches = useMemo(() => filterOptions(options, query), [options, query]);

  const setButton = (node: HTMLButtonElement | null): void => {
    button.current = node;
    if (typeof triggerRef === 'function') {
      triggerRef(node);
    } else if (triggerRef) {
      (triggerRef as { current: HTMLButtonElement | null }).current = node;
    }
  };

  const close = (): void => {
    setOpen(false);
    setQuery('');
  };

  const toggle = (): void => {
    if (open) {
      close();
      return;
    }
    const at = options.findIndex((option) => option.value === value);
    setActive(Math.max(0, at));
    setPlacement(button.current ? placementFor(button.current) : null);
    setOpen(true);
  };

  const choose = (option: SelectOption): void => {
    onChange(option.value);
    close();
    button.current?.focus();
  };

  useEffect(() => {
    if (!open) {
      return;
    }
    const outside = (event: MouseEvent): void => {
      const target = event.target as Node;
      if (!popup.current?.contains(target) && !button.current?.contains(target)) {
        close();
      }
    };
    const scrolled = (event: Event): void => {
      if (!popup.current?.contains(event.target as Node)) {
        close();
      }
    };
    document.addEventListener('mousedown', outside);
    window.addEventListener('scroll', scrolled, true);
    window.addEventListener('resize', close);
    return () => {
      document.removeEventListener('mousedown', outside);
      window.removeEventListener('scroll', scrolled, true);
      window.removeEventListener('resize', close);
    };
  }, [open]);

  useLayoutEffect(() => {
    if (open) {
      list.current?.children[active]?.scrollIntoView({ block: 'nearest' });
    }
  }, [open, active, matches]);

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>): void => {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      setActive((current) => moveIndex(current, event.key === 'ArrowDown' ? 1 : -1, matches.length));
    } else if (event.key === 'Enter') {
      event.preventDefault();
      const picked = matches[active];
      if (picked) {
        choose(picked);
      }
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close();
      button.current?.focus();
    }
  };

  const style: CSSProperties | undefined = placement ? { left: placement.left, width: placement.width, maxHeight: placement.maxHeight, top: placement.top, bottom: placement.bottom } : undefined;

  return (
    <>
      <button ref={setButton} type="button" id={id} aria-label={label} aria-haspopup="listbox" aria-expanded={open} title={title} className={`${className} truncate text-left`} onClick={toggle}>
        {labelOf(options, value, NO_SELECTION)} {CHEVRON}
      </button>
      {open &&
        style &&
        createPortal(
          <div ref={popup} style={style} className="fixed z-50 flex flex-col rounded border border-line bg-panel text-fg shadow-lg">
            <input
              autoFocus
              aria-label={SEARCH_PLACEHOLDER}
              placeholder={SEARCH_PLACEHOLDER}
              className="m-1 rounded border border-line bg-bg px-2 py-1 outline-none focus:border-accent"
              value={query}
              onChange={(event) => {
                setQuery(event.target.value);
                setActive(0);
              }}
              onKeyDown={onKeyDown}
            />
            <ul ref={list} role="listbox" aria-label={label} className="min-h-0 flex-1 overflow-y-auto p-1">
              {matches.map((option, index) => (
                <li
                  key={option.value}
                  role="option"
                  aria-selected={option.value === value}
                  className={`cursor-pointer rounded px-2 py-1 ${index === active ? 'bg-accent/15' : ''} ${option.value === value ? 'font-semibold' : ''}`}
                  onMouseEnter={() => setActive(index)}
                  onClick={() => choose(option)}
                >
                  {option.label}
                </li>
              ))}
              {matches.length === 0 && <li className="px-2 py-1 text-muted">{NO_MATCH}</li>}
            </ul>
          </div>,
          document.body,
        )}
    </>
  );
}

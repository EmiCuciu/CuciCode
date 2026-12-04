/** How long the Copy button says "Copied" after a click. */
export const COPIED_FEEDBACK_MS = 1500;

/** The language of a fenced block from its `language-x` class, or null for a block without one. */
export function codeLanguage(className: string | undefined): string | null {
  const match = /(?:^|\s)language-([\w+#.-]+)/.exec(className ?? '');
  return match?.[1] ?? null;
}

interface HastNode {
  type: string;
  value?: string;
  children?: HastNode[];
}

/** The plain text of a syntax tree node, so Copy gets the code without the highlighting markup. */
export function nodeText(node: HastNode | undefined): string {
  if (!node) {
    return '';
  }
  if (node.type === 'text') {
    return node.value ?? '';
  }
  return (node.children ?? []).map(nodeText).join('');
}

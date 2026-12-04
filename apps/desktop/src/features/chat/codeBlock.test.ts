import { describe, expect, it } from 'vitest';
import { codeLanguage, nodeText } from './codeBlock.ts';

describe('code blocks', () => {
  it('reads the language from the highlighter classes', () => {
    expect(codeLanguage('hljs language-typescript')).toBe('typescript');
    expect(codeLanguage('language-c++')).toBe('c++');
    expect(codeLanguage(undefined)).toBeNull();
    expect(codeLanguage('hljs')).toBeNull();
  });

  it('copies the code without the highlighting markup', () => {
    const tree = { type: 'element', children: [{ type: 'element', children: [{ type: 'text', value: 'const' }] }, { type: 'text', value: ' x = 1;' }] };
    expect(nodeText(tree)).toBe('const x = 1;');
    expect(nodeText(undefined)).toBe('');
  });
});

const unsent = new Map<string, string>();

/** The message a chat's composer held when the chat was last left; kept in memory only. */
export function unsentText(chatId: string): string {
  return unsent.get(chatId) ?? '';
}

/** Remembers what a chat's composer holds; an empty text forgets it. */
export function keepUnsent(chatId: string, text: string): void {
  if (text.length > 0) {
    unsent.set(chatId, text);
  } else {
    unsent.delete(chatId);
  }
}

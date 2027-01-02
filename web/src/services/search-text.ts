/**
 * What the server will search for. It cuts off every Unicode White_Space character, and `trim`
 * leaves one of them (U+0085): a term of it alone would reach the server as an empty one, which
 * lists everything.
 */
export const searchText = (entered: string) =>
  entered.replace(/^[\p{White_Space}\uFEFF]+|[\p{White_Space}\uFEFF]+$/gu, '');

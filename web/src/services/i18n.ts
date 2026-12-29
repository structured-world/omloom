import { createI18n } from 'vue-i18n';
import messages from '../i18n';

export type MessageLanguage = keyof typeof messages;
type MessageSchema = (typeof messages)['en-US'];

// English is the source catalog: an unknown key fails the type check.
declare module 'vue-i18n' {
  export interface DefineLocaleMessage extends MessageSchema {}
}

/** One catalog for components and for the text helpers outside them. */
export const i18n = createI18n<{ message: MessageSchema }, MessageLanguage, false>({
  locale: 'en-US',
  legacy: false,
  messages,
});

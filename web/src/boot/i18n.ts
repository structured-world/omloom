import { defineBoot } from '#q-app';
import { createI18n } from 'vue-i18n';
import messages from '@/i18n';

export type MessageLanguage = keyof typeof messages;
type MessageSchema = (typeof messages)['en-US'];

// English is the source catalog: an unknown key fails the type check.
declare module 'vue-i18n' {
  export interface DefineLocaleMessage extends MessageSchema {}
}

export const i18n = createI18n<{ message: MessageSchema }, MessageLanguage, false>({
  locale: 'en-US',
  legacy: false,
  messages,
});

export default defineBoot(({ app }) => {
  app.use(i18n);
});

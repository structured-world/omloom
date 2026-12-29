/// <reference types="@quasar/app-vite/client" />

// The package exports this preset without type declarations.
declare module '@quasar/app-vite/eslint' {
  const preset: { configs: { recommended(): { ignores: string[] }[] } };
  export default preset;
}

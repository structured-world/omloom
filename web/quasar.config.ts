import { defineConfig } from '#q-app';
import { fileURLToPath } from 'node:url';

export default defineConfig(() => ({
  boot: ['i18n'],
  css: ['app.scss'],
  // Bundled with the build: an installation may have no Internet access.
  extras: ['material-icons-outlined', 'material-icons'],
  build: {
    target: {
      browser: ['es2022', 'firefox115', 'chrome115', 'safari15'],
      node: 'node24',
    },
    typescript: {
      strict: true,
      vueShim: true,
      // Tests run in Node and have their own configuration.
      extendTsConfig(tsConfig) {
        tsConfig.exclude = [...(tsConfig.exclude ?? []), './../browser', './../tests'];
      },
    },
    // The host serves static files and has no application fallback.
    vueRouterMode: 'hash',
    distDir: '../dist/app',
    allowOutsideProjectDistDir: true,
    sourcemap: true,
    vitePlugins: [
      [
        '@intlify/unplugin-vue-i18n/vite',
        { include: [fileURLToPath(new URL('./src/i18n/**', import.meta.url))] },
      ],
      [
        'vite-plugin-checker',
        {
          vueTsc: true,
          eslint: { lintCommand: 'eslint --max-warnings 0 src *.ts', useFlatConfig: true },
        },
        { server: false },
      ],
    ],
  },
  devServer: {
    open: false,
    // The proxy acts as the test operator, so other machines must not reach it.
    host: '127.0.0.1',
    port: 9000,
    // The host answers only requests that name its own address.
    proxy: {
      '/omloom.workspace.v1.Workspace': { target: 'http://127.0.0.1:9086', changeOrigin: true },
    },
  },
  framework: {
    iconSet: 'material-icons-outlined',
    plugins: ['AppVisibility', 'Dialog', 'Notify'],
  },
  animations: [],
}));

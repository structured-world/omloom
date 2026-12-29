import autoprefixer from 'autoprefixer';

export default {
  plugins: [
    // Quasar's Sass sources carry no vendor prefixes. The browsers match `build.target`.
    autoprefixer({ overrideBrowserslist: ['firefox 115', 'chrome 115', 'safari 15'] }),
  ],
};

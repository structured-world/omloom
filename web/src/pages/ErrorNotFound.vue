<template>
  <div class="fullscreen column flex-center text-center q-pa-md">
    <h1>{{ $t('notFound.title') }}</h1>
    <p class="text-grey-8">{{ $t('notFound.hint') }}</p>
    <q-btn unelevated rounded no-caps color="primary" to="/" :label="$t('notFound.open')" />
  </div>
</template>

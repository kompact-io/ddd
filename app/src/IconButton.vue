<script setup>
import { inject } from "vue";
import AppIcon from "./AppIcon.vue";

const iconOnly = inject("iconsOnly", false);
defineProps({
  icon: { type: String, required: true },
  label: { type: String, required: true },
  type: { type: String, default: "button" },
});
</script>

<template>
  <button :type="type" class="icon-button" :class="{ 'icon-only': iconOnly }"
    :title="iconOnly ? $attrs['aria-label'] ?? label : undefined">
    <AppIcon :name="icon" />
    <span :class="{ 'visually-hidden': iconOnly }">{{ label }}</span>
    <slot />
  </button>
</template>

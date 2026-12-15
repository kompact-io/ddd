<script setup>
import { onUnmounted, ref, watch } from "vue";
import IconButton from "./IconButton.vue";
import { checkServerBuild } from "./server-info.js";

const props = defineProps({
  server: String,
  label: { type: String, required: true },
});
const emit = defineEmits(["notice"]);
const pending = ref(false);
let active;

function clear() {
  active?.abort();
  active = undefined;
  pending.value = false;
}
watch(() => props.server, clear, { flush: "sync" });
onUnmounted(clear);

// The response goes out as a toast. Say Ok or Fail first; a version
// mismatch is usually no issue for the user, so it stays an Ok with the
// values kept short rather than a warning.
const short = (value) => (value.length > 9 ? `${value.slice(0, 8)}…` : value);

function pingMessage(result) {
  switch (result.status) {
    case "match": return `Ok: ${props.label} build matches the app.`;
    case "unknown": return `Ok: ${props.label} reachable; build revision unknown.`;
    case "unavailable": return `Fail: ${props.label} unreachable or has no build info.`;
    default:
      return `Ok: ${props.label} build differs (${result.differences
        .map(({ field, local, server }) => `${field.toLowerCase()} ${short(local)} vs ${short(server)}`)
        .join("; ")}).`;
  }
}

async function check() {
  clear();
  const request = active = new AbortController();
  pending.value = true;
  const checked = await checkServerBuild(props.server, { signal: request.signal });
  if (request !== active) return;
  active = undefined;
  pending.value = false;
  emit("notice", pingMessage(checked));
}
</script>

<template>
  <div class="actions">
    <IconButton icon="ping" :label="pending ? 'Pinging…' : 'Ping'" :aria-busy="pending" :disabled="!server || pending" @click="check" />
  </div>
</template>

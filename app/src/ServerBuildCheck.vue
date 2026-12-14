<script setup>
import { onUnmounted, ref, watch } from "vue";
import { checkServerBuild } from "./server-info.js";

const props = defineProps({
  server: String,
  label: { type: String, required: true },
});
const result = ref(null);
const pending = ref(false);
let active;

function clear() {
  active?.abort();
  active = undefined;
  pending.value = false;
  result.value = null;
}
watch(() => props.server, clear, { flush: "sync" });
onUnmounted(clear);

async function check() {
  clear();
  const request = active = new AbortController();
  pending.value = true;
  const checked = await checkServerBuild(props.server, { signal: request.signal });
  if (request !== active) return;
  result.value = checked;
  pending.value = false;
  active = undefined;
}
</script>

<template>
  <div class="stack">
    <div class="actions">
      <button type="button" :disabled="!server || pending" @click="check">Check {{ label }} build</button>
    </div>
    <div role="status">
      <p v-if="pending">Checking {{ label }}…</p>
      <p v-else-if="result?.status === 'match'">Build matches the app.</p>
      <p v-else-if="result?.status === 'unavailable'">Build not verified (build info unavailable).</p>
      <p v-else-if="result?.status === 'unknown'">Build not verified (unknown revision).</p>
      <template v-else-if="result?.status === 'warning'">
        <p><strong>Warning:</strong> The server reports a different build.</p>
        <ul>
          <li v-for="{ field, local, server } in result.differences" :key="field">
            {{ field }}: app <code>{{ local }}</code>, server <code>{{ server }}</code>
          </li>
        </ul>
        <p v-if="!result.revisionVerified">Git revision not verified (unknown revision).</p>
      </template>
    </div>
  </div>
</template>

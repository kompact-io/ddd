<script setup>
import { onUnmounted, ref } from "vue";
import IconButton from "./IconButton.vue";
import Scan from "./Scan.vue";

defineProps({ kind: String, busy: Boolean });
const emit = defineEmits(["submit", "clear", "camera"]);
const pasted = ref("");
const scanning = ref(false);
let active = true;
onUnmounted(() => { active = false; });

function read(text) {
  scanning.value = false;
  pasted.value = text;
  emit("submit", text.trim());
}
</script>

<template>
  <form class="stack code-input" @submit.prevent="read(pasted)">
    <IconButton :icon="scanning ? 'stop' : 'scan'" :label="scanning ? 'Stop camera' : 'Scan QR'"
      :aria-expanded="scanning" :disabled="busy" @click="scanning = !scanning; $emit('clear')" />
    <Scan
      v-if="scanning"
      @result="(text) => active && scanning && read(text)"
      @error="() => { if (active && scanning) { scanning = false; $emit('camera'); } }"
    />
    <label for="read-code">Or paste the {{ kind }} link or code</label>
    <textarea
      id="read-code" v-model="pasted" rows="3" spellcheck="false" autocapitalize="off" autocomplete="off"
      placeholder="ddd:v1:read:…" :disabled="busy" @input="$emit('clear')"
    ></textarea>
    <IconButton type="submit" class="primary" icon="forward"
      :label="busy ? 'Checking…' : `Check ${kind}`" :aria-busy="busy" :disabled="!pasted.trim() || busy" />
  </form>
</template>

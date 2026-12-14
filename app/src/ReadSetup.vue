<script setup>
import { onUnmounted, ref } from "vue";
import IconButton from "./IconButton.vue";
import Scan from "./Scan.vue";

defineProps({ action: String, title: String, busy: Boolean, error: String });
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
    <div class="actions code-actions">
      <h3 v-if="title">{{ title }}</h3>
      <IconButton :icon="scanning ? 'stop' : 'scan'" :label="scanning ? 'Stop' : 'Scan'"
        :aria-label="scanning ? 'Stop camera' : 'Scan QR code'" :disabled="busy" @click="scanning = !scanning; $emit('clear')" />
      <IconButton v-if="title" type="submit" class="primary" icon="plus"
        :label="busy ? 'Checking…' : action" :aria-busy="busy" :disabled="!pasted.trim() || busy" />
    </div>
    <Scan
      v-if="scanning"
      @result="(text) => active && scanning && read(text)"
      @error="() => { if (active && scanning) { scanning = false; $emit('camera'); } }"
    />
    <label for="setup-code">Or paste a member’s code</label>
    <textarea
      id="setup-code" v-model="pasted" rows="3" spellcheck="false" autocapitalize="off" autocomplete="off"
      placeholder="ddd:v1:chat:…" :disabled="busy" :aria-invalid="!!error"
      :aria-describedby="[title && 'setup-hint', error && 'setup-error'].filter(Boolean).join(' ') || undefined"
      @input="$emit('clear')"
    ></textarea>
    <small v-if="title" id="setup-hint">Use their code for this chat. A verifying ID alone can’t add them.</small>
    <span v-if="error" id="setup-error" class="input-error" role="alert">{{ error }}</span>
    <IconButton v-if="!title" type="submit" class="primary" icon="join"
      :label="busy ? 'Checking…' : action" :aria-busy="busy" :disabled="!pasted.trim() || busy" />
  </form>
</template>

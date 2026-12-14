<script setup>
import { computed, nextTick, ref } from "vue";
import qrcode from "qrcode-generator";
import IconButton from "./IconButton.vue";

const props = defineProps({
  value: { type: String, required: true },
  label: { type: String, required: true },
});
const emit = defineEmits(["event", "notice"]);
const visible = ref(false);
const textVisible = ref(false);
const copyFailed = ref(false);
const codeText = ref(null);
const qr = computed(() => {
  if (!visible.value) return "";
  try {
    const q = qrcode(0, "M");
    q.addData(props.value, "Byte");
    q.make();
    const svg = q.createSvgTag({ scalable: true }).replace('fill="black"', 'fill="#631a2d" shape-rendering="crispEdges"');
    return `data:image/svg+xml,${encodeURIComponent(svg)}`;
  } catch {
    return "";
  }
});

function selectCode() {
  const selection = window.getSelection();
  if (!selection || !codeText.value) return;
  const range = document.createRange();
  range.selectNodeContents(codeText.value);
  selection.removeAllRanges();
  selection.addRange(range);
}

async function copy() {
  try {
    await navigator.clipboard.writeText(props.value);
    copyFailed.value = false;
    emit("event", "copied");
    emit("notice", `${props.label} copied.`);
  } catch {
    emit("event", "clipboard");
    copyFailed.value = true;
    textVisible.value = true;
    await nextTick();
    if (document.activeElement === codeText.value) selectCode();
    else codeText.value?.focus();
  }
}
</script>

<template>
  <div class="stack">
    <div class="actions code-actions">
      <slot name="heading" />
      <IconButton :icon="visible ? 'dismiss' : 'qr'" :label="visible ? 'Hide' : 'QR'"
        :aria-expanded="visible" :aria-label="visible ? 'Hide QR code' : 'Show QR code'" @click="visible = !visible" />
      <IconButton icon="copy" label="Copy" aria-label="Copy code" @click="copy" />
      <IconButton :icon="textVisible ? 'dismiss' : 'text'" :label="textVisible ? 'Hide' : 'Text'"
        :aria-expanded="textVisible" :aria-label="textVisible ? 'Hide code text' : 'Show code text'" @click="textVisible = !textVisible" />
    </div>
    <slot />
    <img v-if="qr" class="qr" :src="qr" :alt="`${label} QR code`" />
    <p v-else-if="visible" class="input-error">This code won’t fit in a QR. Use Copy or Text.</p>
    <p v-if="textVisible && copyFailed" class="muted" role="status">The browser couldn’t copy automatically. Copy the selected text instead.</p>
    <pre v-if="textVisible" ref="codeText" class="setup-code" tabindex="0" :aria-label="label" @focus="selectCode"><code>{{ value }}</code></pre>
  </div>
</template>

<script setup>
// Camera QR scanner (needs a secure context: https or localhost).
import QrScanner from "qr-scanner";
import { onBeforeUnmount, onMounted, ref } from "vue";

const emit = defineEmits(["result", "error"]);
const video = ref();
let scanner;
onMounted(() => {
  scanner = new QrScanner(video.value, (r) => emit("result", r.data), { returnDetailedScanResult: true });
  scanner.start().catch((e) => emit("error", e));
});
onBeforeUnmount(() => scanner?.destroy());
</script>

<template>
  <video ref="video" style="width: 100%"></video>
</template>

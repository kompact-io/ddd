<script setup>
defineProps({ name: { type: String, required: true } });

const paths = {
  chats: "M21 11.5a8.5 8.5 0 0 1-8.5 8.5H4l1.5-4A8.5 8.5 0 1 1 21 11.5Z M8 10h9m-9 4h6",
  contacts: "M6 3h13a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H6V3Zm-3 4h5M3 12h5m-5 5h5 M15.5 9a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM10 17a3.5 3.5 0 0 1 7 0",
  events: "M3 12h4l3-7 4 14 3-7h4",
  settings: "M10 3h4l.7 2.6 1.5.9 2.6-.7 2 3.4-1.9 1.9v1.8l1.9 1.9-2 3.4-2.6-.7-1.5.9L14 21h-4l-.7-2.6-1.5-.9-2.6.7-2-3.4 1.9-1.9v-1.8L3.2 9.2l2-3.4 2.6.7 1.5-.9L10 3Z M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z",
  help: "M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM9 9a3 3 0 1 1 5 2.25c-1 .9-2 1.45-2 2.75m0 3h.01",
  plus: "M12 5v14M5 12h14",
  back: "m15 5-7 7 7 7",
  forward: "m9 5 7 7-7 7",
  refresh: "M20 11a8 8 0 0 0-14-4L3 10m0-6v6h6m-5 3a8 8 0 0 0 14 4l3-3m0 6v-6h-6",
  send: "m22 2-7 20-4-9-9-4 20-7Zm0 0L11 13",
  download: "M12 3v12m-5-5 5 5 5-5M4 16v5h16v-5",
  save: "M4 3h12l4 4v14H4V3Zm4 0v6h8V3M8 21v-8h8v8",
  trash: "M3 6h18M8 6V4h8v2M5 6l1 14h12l1-14M10 10v6m4-6v6",
  dismiss: "m6 6 12 12M18 6 6 18",
  key: "M15 3a6 6 0 0 0-5.6 8.1L3 17.5V21h3.5l2-2H11v-2.5l2-2A6 6 0 1 0 15 3Zm2 5h.01",
  upload: "M12 16V4m-5 5 5-5 5 5M4 16v5h16v-5",
  archive: "M3 4h18v4H3Zm2 4v12h14V8m-10 4h6",
  restore: "M3 9h6m-6 0V3m0 6 4-4a8 8 0 1 1-1 12",
  join: "M12 4h8v16h-8M3 12h12m-4-4 4 4-4 4",
  edit: "m4 16-1 5 5-1L21 7l-4-4ZM14 6l4 4",
  qr: "M3 3h6v6H3Zm12 0h6v6h-6ZM3 15h6v6H3Zm12 0h3m-3 3v3m6-6v6h-3",
  scan: "M8 3H3v5m13-5h5v5M3 16v5h5m13-5v5h-5M6 12h12",
  stop: "M6 6h12v12H6Z",
  copy: "M8 8h12v12H8Zm8-4H4v12",
  text: "M4 5h16M4 10h16M4 15h16M4 20h10",
  invite: "M3 12h12m-4-4 4 4-4 4M16 4h5v16h-5",
  accept: "M21 12H9m4-4-4 4 4 4M8 4H3v16h5",
  ping: "M5.5 13a9.5 9.5 0 0 1 13 0M8.6 15.7a5.1 5.1 0 0 1 6.8 0M12 18.2h.01",
};
</script>

<template>
  <svg class="icon" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
    <path :d="paths[name]" />
  </svg>
</template>

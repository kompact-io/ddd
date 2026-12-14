<script setup>
import { nextTick, ref, useId } from "vue";
import IconButton from "./IconButton.vue";

const props = defineProps({
  label: { type: String, required: true },
  value: { type: [String, Number], required: true },
  display: String,
  hint: String,
  inputAttrs: Object,
  disabled: Boolean,
  save: { type: Function, required: true },
});

const id = useId();
const editing = ref(false);
const saving = ref(false);
const draft = ref("");
const error = ref("");
const field = ref();
const editButton = ref();

async function begin() {
  draft.value = props.value;
  error.value = "";
  editing.value = true;
  await nextTick();
  field.value?.focus();
}

async function cancel() {
  if (!editing.value || saving.value) return;
  editing.value = false;
  error.value = "";
  await nextTick();
  editButton.value?.$el.focus();
}

async function submit() {
  if (!editing.value || saving.value || props.disabled) return;
  saving.value = true;
  error.value = "";
  try {
    await props.save(draft.value);
    editing.value = false;
  } catch (e) {
    error.value = e.message;
  } finally {
    saving.value = false;
  }
  await nextTick();
  if (editing.value) field.value?.focus();
  else editButton.value?.$el.focus();
}
</script>

<template>
  <form class="inline-edit stack" @submit.prevent="submit" @keydown.esc.prevent="cancel">
    <div class="inline-edit-row">
      <div class="inline-edit-field">
        <template v-if="editing">
          <label :for="id">{{ label }}</label>
          <input v-bind="inputAttrs" :id="id" ref="field" v-model="draft" :disabled="disabled || saving"
            :aria-invalid="!!error" :aria-describedby="[hint && `${id}-hint`, error && `${id}-error`].filter(Boolean).join(' ') || undefined"
            @input="error = ''" />
        </template>
        <template v-else>
          <strong>{{ label }}</strong>
          <span>{{ display ?? value }}</span>
        </template>
      </div>
      <div class="actions">
        <template v-if="editing">
          <IconButton icon="dismiss" label="Cancel" :disabled="saving" @click="cancel" />
          <IconButton type="submit" class="primary" icon="save" label="Save" :aria-label="`Save ${label.toLowerCase()}`"
            :aria-busy="saving" :disabled="disabled || saving" />
        </template>
        <IconButton v-else ref="editButton" icon="edit" label="Edit" :aria-label="`Edit ${label.toLowerCase()}`"
          :disabled="disabled" @click="begin" />
      </div>
    </div>
    <small v-if="hint" :id="`${id}-hint`">{{ hint }}</small>
    <p v-if="error" :id="`${id}-error`" class="input-error" role="alert">{{ error }}</p>
  </form>
</template>

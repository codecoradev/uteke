<script setup>
defineProps({ badge: { type: String, required: true } })
const cls = { 'Self-host': 'sh', Cloud: 'cl', 'Self-host+Cloud': 'both' }
</script>

<template>
  <span class="uteke-badge" :class="cls[badge]">{{ badge }}</span>
</template>

<style scoped>
.uteke-badge {
  display: inline-block;
  font-size: 0.72rem;
  font-weight: 600;
  line-height: 1;
  padding: 0.28rem 0.6rem;
  border-radius: 999px;
  vertical-align: middle;
  margin-left: 0.5rem;
  border: 1px solid transparent;
}
.uteke-badge.sh {
  color: #2563eb;
  background: rgba(37, 99, 235, 0.09);
  border-color: rgba(37, 99, 235, 0.25);
}
.uteke-badge.cl {
  color: #d97706;
  background: rgba(217, 119, 6, 0.09);
  border-color: rgba(217, 119, 6, 0.3);
}
.uteke-badge.both {
  color: #059669;
  background: rgba(5, 150, 105, 0.09);
  border-color: rgba(5, 150, 105, 0.3);
}
:root.dark .uteke-badge.sh { color: #60a5fa; }
:root.dark .uteke-badge.cl { color: #fbbf24; }
:root.dark .uteke-badge.both { color: #34d399; }
</style>

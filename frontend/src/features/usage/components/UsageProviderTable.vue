<template>
  <UsageStatsTable
    kind="provider"
    :items="data"
    :is-admin="isAdmin"
  />
</template>

<script setup lang="ts">
import UsageStatsTable from './UsageStatsTable.vue'
import type { ProviderStatsItem } from '../types'

defineProps<{
  data: ProviderStatsItem[]
  isAdmin: boolean
}>()
</script>

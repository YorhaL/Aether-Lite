<template>
  <HealthMonitorView
    :is-admin="isAdminPage"
    :can-manage-publication="canManagePublication"
  />
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import HealthMonitorView from '@/features/health-monitor/HealthMonitorView.vue'

const route = useRoute()
const authStore = useAuthStore()
const isAdminPage = computed(() => route.path.startsWith('/admin'))
const canManagePublication = computed(() => isAdminPage.value && authStore.isAdmin)
</script>

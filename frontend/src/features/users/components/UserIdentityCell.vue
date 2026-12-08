<template>
  <div class="flex min-w-0 max-w-[240px] items-center gap-2.5">
    <Avatar class="h-9 w-9 flex-shrink-0 ring-1 ring-border/50">
      <AvatarFallback class="bg-primary text-xs font-bold text-white">
        {{ row.user.username.charAt(0).toUpperCase() }}
      </AvatarFallback>
    </Avatar>
    <div class="min-w-0 flex-1">
      <div class="mb-0.5 flex items-center gap-1.5">
        <div
          class="truncate text-sm font-semibold"
          :title="row.user.username"
        >
          {{ row.user.username }}
        </div>
        <Badge
          :variant="row.roleBadgeVariant"
          class="h-5 flex-shrink-0 px-1.5 py-0 text-[10px] font-medium"
        >
          {{ row.roleLabel }}
        </Badge>
      </div>
      <div
        class="truncate text-xs text-muted-foreground"
        :title="row.user.email || '-'"
      >
        {{ row.user.email || '-' }}
      </div>
      <div
        v-if="showGroups && row.user.groups?.length"
        class="mt-1 flex flex-wrap gap-1"
      >
        <Badge
          v-for="group in row.user.groups"
          :key="group.id"
          variant="outline"
          class="h-5 px-1.5 py-0 text-[10px]"
        >
          {{ group.name }}
        </Badge>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import Badge from '@/components/ui/badge.vue'
import Avatar from '@/components/ui/avatar.vue'
import AvatarFallback from '@/components/ui/avatar-fallback.vue'
import type { UserManagementRow } from './user-management-types'

withDefaults(defineProps<{
  row: UserManagementRow
  showGroups?: boolean
}>(), {
  showGroups: true,
})

</script>

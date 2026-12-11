<script setup lang="ts">
import { computed, useSlots } from 'vue'
import { Card } from '@/components/ui'
import { cn } from '@/lib/utils'

export type ResponsiveBreakpoint = 'sm' | 'md' | 'xl'

const props = withDefaults(
  defineProps<{
    title?: string
    description?: string
    loading?: boolean
    empty?: boolean
    breakpoint?: ResponsiveBreakpoint
    cardClass?: string
    headerClass?: string
    desktopClass?: string
    mobileClass?: string
  }>(),
  {
    title: undefined,
    description: undefined,
    loading: false,
    empty: false,
    breakpoint: 'xl',
    cardClass: undefined,
    headerClass: undefined,
    desktopClass: undefined,
    mobileClass: undefined,
  }
)

const slots = useSlots()

const hasHeader = computed(
  () =>
    Boolean(
      props.title ||
        props.description ||
        slots.header ||
        slots.title ||
        slots.actions
    )
)

const desktopVisibilityClass = computed(() => {
  switch (props.breakpoint) {
    case 'sm':
      return 'hidden sm:block'
    case 'md':
      return 'hidden md:block'
    case 'xl':
    default:
      return 'hidden xl:block'
  }
})

const mobileVisibilityClass = computed(() => {
  switch (props.breakpoint) {
    case 'sm':
      return 'sm:hidden'
    case 'md':
      return 'md:hidden'
    case 'xl':
    default:
      return 'xl:hidden'
  }
})
</script>

<template>
  <Card :class="cn('overflow-hidden', cardClass)">
    <div
      v-if="hasHeader"
      :class="cn('flex flex-col gap-3 border-b border-border/70 px-4 py-3.5 sm:flex-row sm:items-center sm:justify-between sm:px-5', headerClass)"
    >
      <slot name="header">
        <div class="min-w-0">
          <slot name="title">
            <h3
              v-if="title"
              class="text-sm font-semibold text-foreground"
            >
              {{ title }}
            </h3>
            <p
              v-if="description"
              class="mt-0.5 text-xs text-muted-foreground"
            >
              {{ description }}
            </p>
          </slot>
        </div>
        <div
          v-if="slots.actions"
          class="flex flex-wrap items-center gap-2"
        >
          <slot name="actions" />
        </div>
      </slot>
    </div>

    <slot name="before-content" />

    <div v-if="loading">
      <slot name="loading">
        <div class="flex items-center justify-center py-12">
          <span
            class="inline-block h-6 w-6 animate-spin rounded-full border-2 border-muted-foreground/30 border-t-primary"
            aria-hidden="true"
          />
        </div>
      </slot>
    </div>

    <div v-else-if="empty">
      <slot name="empty" />
    </div>

    <template v-else>
      <div :class="cn(desktopVisibilityClass, desktopClass)">
        <slot name="desktop" />
      </div>
      <div :class="cn(mobileVisibilityClass, mobileClass)">
        <slot name="mobile" />
      </div>
    </template>

    <slot name="footer" />
    <slot name="pagination" />
  </Card>
</template>

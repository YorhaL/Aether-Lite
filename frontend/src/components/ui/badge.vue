<script setup lang="ts">
import { cva } from 'class-variance-authority'
import { cn } from '@/lib/utils'
import { computed } from 'vue'

const props = withDefaults(defineProps<Props>(), {
  variant: 'default',
  class: undefined,
})

const badgeVariants = cva(
  'inline-flex shrink-0 items-center whitespace-nowrap rounded-full border px-2.5 py-0.5 text-xs font-semibold leading-none transition-colors focus:outline-none focus:ring-2 focus:ring-ring focus:ring-offset-2',
  {
    variants: {
      variant: {
        default:
          'border-transparent bg-primary text-primary-foreground hover:bg-primary/85',
        secondary:
          'border-border/50 bg-secondary text-secondary-foreground hover:bg-secondary/80',
        destructive:
          'border-transparent bg-destructive/90 text-destructive-foreground hover:bg-destructive',
        outline: 'text-foreground border-border bg-card/50',
        'outline-transparent': 'text-foreground border-border bg-transparent',
        success:
          'border-emerald-500/25 bg-emerald-500/12 text-emerald-700 hover:bg-emerald-500/18 dark:border-emerald-400/25 dark:bg-emerald-500/15 dark:text-emerald-300',
        warning:
          'border-amber-500/30 bg-amber-500/15 text-amber-700 hover:bg-amber-500/22 dark:border-amber-400/30 dark:bg-amber-500/15 dark:text-amber-300',
        dark:
          'border-border/60 bg-foreground text-background hover:bg-foreground/85 dark:bg-muted dark:text-foreground',
      },
    },
    defaultVariants: {
      variant: 'default',
    },
  }
)

interface Props {
  variant?: 'default' | 'secondary' | 'destructive' | 'outline' | 'outline-transparent' | 'success' | 'warning' | 'dark'
  class?: string
}

const badgeClass = computed(() =>
  cn(badgeVariants({ variant: props.variant }), props.class)
)
</script>

<template>
  <div :class="badgeClass">
    <slot />
  </div>
</template>

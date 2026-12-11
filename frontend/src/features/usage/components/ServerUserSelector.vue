<template>
  <div
    ref="rootRef"
    :class="{ relative: dropdown }"
  >
    <button
      v-if="dropdown"
      type="button"
      class="flex h-8 w-full min-w-0 cursor-pointer items-center justify-between gap-2 rounded-2xl border border-border/60 bg-card/80 px-4 py-2 text-left text-xs text-foreground shadow-sm backdrop-blur transition-all focus:border-primary/60 focus:outline-none focus:ring-2 focus:ring-primary/40"
      :aria-label="selectedLabel"
      :aria-expanded="open"
      @keydown.esc="open = false"
      @click="open = !open"
    >
      <span class="truncate">{{ selectedLabel }}</span>
      <ChevronDown class="h-4 w-4 shrink-0 text-muted-foreground opacity-50" />
    </button>

    <div
      v-if="!dropdown || open"
      :class="{ 'absolute left-0 top-full z-50 mt-1 w-64 rounded-2xl border border-border bg-card p-1 text-foreground shadow-2xl backdrop-blur-xl': dropdown }"
    >
      <div class="relative mb-1">
        <Search class="absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground" />
        <Input
          v-model="searchText"
          class="h-8 pl-8 text-xs"
          :placeholder="t('userStats.search.user')"
          @keydown.stop
        />
      </div>

      <div class="max-h-64 overflow-y-auto pr-0.5">
        <button
          v-for="option in options"
          :key="option.id"
          type="button"
          class="relative flex w-full items-center rounded-lg py-1.5 pl-8 pr-2 text-left text-sm transition-colors hover:bg-accent focus:bg-accent"
          :class="{ 'my-1 border-t border-border/60 pt-1': option.pinned }"
          @click="selectUser(option.id)"
        >
          <Check
            class="absolute left-2 h-4 w-4"
            :class="modelValue === option.id ? 'opacity-100' : 'opacity-0'"
          />
          <span class="min-w-0">
            <span class="block truncate">{{ option.label }}</span>
            <span
              v-if="option.email && option.email !== option.label"
              class="block truncate text-xs text-muted-foreground"
            >{{ option.email }}</span>
          </span>
        </button>

        <div
          v-if="loading"
          class="px-3 py-6 text-center text-xs text-muted-foreground"
        >
          {{ t('common.loading') }}
        </div>
        <div
          v-else-if="loadError"
          role="alert"
          class="px-3 py-4 text-center text-xs text-destructive"
        >
          {{ t('ui.failedToLoadUsers') }} <button
            type="button"
            class="ml-2 underline"
            @click="retries++"
          >
            {{ t('common.retry') }}
          </button>
        </div>
        <div
          v-else-if="users.length === 0"
          class="px-3 py-6 text-center text-xs text-muted-foreground"
        >
          {{ t('ui.noUsersFound') }}
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { computedAsync, onClickOutside, refDebounced } from '@vueuse/core'
import { Check, ChevronDown, Search } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import { Input } from '@/components/ui'
import { usersApi } from '@/api/users'

export interface UserOption {
  id: string
  username: string
  email: string
}

/** Searches users on the server; the selected user stays listed even when a search misses it. */
const props = withDefaults(defineProps<{
  modelValue: string
  initialUsers?: UserOption[]
  dropdown?: boolean
}>(), {
  initialUsers: () => [],
  dropdown: false,
})

const emit = defineEmits<{ 'update:modelValue': [value: string] }>()

const { t } = useI18n()

const rootRef = ref<HTMLElement | null>(null)
const open = ref(false)
const loading = ref(false)
const loadError = ref(false)
const retries = ref(0)
const knownUsers = ref(new Map<string, UserOption>())
const searchText = ref('')
const debouncedSearch = refDebounced(searchText, 300)
// The dropdown variant only queries the server once it has been opened.
const activated = ref(!props.dropdown)

function rememberUsers(nextUsers: UserOption[]) {
  knownUsers.value = new Map([...knownUsers.value, ...nextUsers.map(user => [user.id, user] as const)])
}

const users = computedAsync(async () => {
  void retries.value
  const search = debouncedSearch.value
  if (!activated.value) return props.initialUsers
  loadError.value = false
  try {
    const result = await usersApi.getAllUsers({ search, skip: 0, limit: 50, cacheTtlMs: search.trim() ? 0 : 30_000 })
    const options = result.map(user => ({ id: user.id, username: user.username, email: user.email ?? '' }))
    rememberUsers(options)
    return options
  } catch {
    loadError.value = true
    return []
  }
}, props.initialUsers, loading)

const labelOf = (user: UserOption) => user.username || user.email || user.id
const selectedLabel = computed(() => {
  if (props.modelValue === '__all__') return t('ui.allUsers')
  const user = knownUsers.value.get(props.modelValue)
  return user ? labelOf(user) : `User ${props.modelValue}`
})
const options = computed(() => {
  const selected = knownUsers.value.get(props.modelValue)
  const pinned = selected && !users.value.some(user => user.id === selected.id) ? [{ ...selected, pinned: true }] : []
  return [
    { id: '__all__', label: t('ui.allUsers'), email: '', pinned: false },
    ...[...pinned, ...users.value].map(user => ({ pinned: false, ...user, label: labelOf(user) })),
  ]
})

watch(() => props.initialUsers, rememberUsers, { immediate: true })
watch(open, (isOpen) => {
  if (isOpen) activated.value = true
})
onClickOutside(rootRef, () => {
  open.value = false
})

function selectUser(value: string) {
  emit('update:modelValue', value)
  open.value = false
}
</script>

<template>
  <Teleport to="body">
    <Transition
      appear
      enter-active-class="transition-opacity duration-200 [&_.drawer-panel]:transition-transform [&_.drawer-panel]:duration-[250ms]"
      leave-active-class="transition-opacity duration-200 [&_.drawer-panel]:transition-transform [&_.drawer-panel]:duration-[250ms]"
      enter-from-class="opacity-0 [&_.drawer-panel]:translate-x-full"
      leave-to-class="opacity-0 [&_.drawer-panel]:translate-x-full"
    >
      <div
        v-if="open && (loading.drawer || provider)"
        class="fixed inset-0 z-50 flex justify-end"
      >
        <div
          class="absolute inset-0 bg-black/30"
          @click="close"
        />

        <Card class="drawer-panel relative h-full w-full overflow-y-auto rounded-none shadow-2xl sm:w-[700px] sm:max-w-[90vw]">
          <div
            v-if="loading.drawer"
            class="flex items-center justify-center py-12"
          >
            <Loader2 class="h-8 w-8 animate-spin text-primary" />
          </div>

          <template v-else-if="provider">
            <div class="sticky top-0 z-10 bg-background border-b px-4 sm:px-6 pt-4 sm:pt-6 pb-3">
              <div class="flex items-center justify-between gap-x-3 sm:gap-x-4 flex-wrap">
                <div class="flex items-center gap-2 min-w-0">
                  <h2 class="text-lg sm:text-xl font-bold truncate">
                    {{ provider.name }}
                  </h2>
                  <Badge
                    :variant="provider.is_active ? 'default' : 'secondary'"
                    class="text-xs shrink-0"
                  >
                    {{ provider.is_active ? t('ui.activee85e590') : t('ui.disable4e6fd0e') }}
                  </Badge>
                </div>
                <div class="flex items-center gap-1 shrink-0">
                  <IconButtons :actions="headerActions(provider)" />
                </div>
              </div>

              <a
                v-if="website"
                :href="website"
                target="_blank"
                rel="noopener noreferrer"
                class="-mt-0.5 text-xs text-muted-foreground hover:text-primary hover:underline transition-colors truncate block"
                :title="website"
              >{{ website }}</a>

              <div class="flex items-center gap-1.5 flex-wrap mt-3">
                <span
                  v-if="loading.endpoints && endpoints.length === 0"
                  class="inline-flex items-center gap-1.5 text-xs text-muted-foreground"
                >
                  <Loader2 class="w-3.5 h-3.5 animate-spin" />
                  {{ t('ui.loadingEndpoints') }}
                </span>
                <template v-else-if="endpoints.length > 0">
                  <span
                    v-for="endpoint in endpoints"
                    :key="endpoint.id"
                    class="text-xs px-2 py-0.5 rounded-md border border-border bg-background hover:bg-accent hover:border-accent-foreground/20 cursor-pointer transition-colors font-medium"
                    :class="{ 'opacity-40': !endpoint.is_active }"
                    :title="t('ui.editEndpoint')"
                    @click="dialog = 'endpoint'"
                  >{{ formatApiFormat(endpoint.api_format) }}</span>
                  <span
                    class="text-xs px-2 py-0.5 rounded-md border border-dashed border-border hover:bg-accent hover:border-accent-foreground/20 cursor-pointer transition-colors text-muted-foreground"
                    :title="t('ui.editEndpoint')"
                    @click="dialog = 'endpoint'"
                  >{{ t('ui.edit0518365') }}</span>
                </template>
                <Button
                  v-else
                  variant="outline"
                  size="sm"
                  class="h-7 text-xs"
                  @click="dialog = 'endpoint'"
                >
                  <Plus class="w-3 h-3 mr-1" />
                  {{ t('ui.addApiEndpoint') }}
                </Button>
              </div>
            </div>

            <div class="space-y-6 p-4 sm:p-6">
              <Card class="overflow-hidden">
                <div class="flex items-center justify-between border-b border-border/60 p-4">
                  <h3 class="text-sm font-semibold">
                    {{ t('lite.text25c51c2f') }}
                  </h3>
                  <Button
                    v-if="endpoints.length > 0"
                    variant="outline"
                    size="sm"
                    class="h-9"
                    @click="openKeyDialog('key', null)"
                  >
                    <Plus class="mr-1.5 h-3.5 w-3.5" />
                    {{ t('lite.text0f17b63b') }}
                  </Button>
                </div>

                <div
                  v-if="loading.keys"
                  class="flex items-center justify-center gap-2 py-12 text-sm text-muted-foreground"
                >
                  <Loader2 class="h-4 w-4 animate-spin" />
                  {{ t('lite.text010ef7c7') }}
                </div>

                <div
                  v-else-if="keys.length > 0"
                  class="divide-y divide-border/40"
                >
                  <div
                    v-for="key in keys"
                    :key="key.id"
                    class="flex items-center justify-between gap-3 px-4 py-3 transition-colors hover:bg-muted/30"
                    :class="{ 'opacity-40 bg-muted/20': !key.is_active }"
                  >
                    <div class="flex flex-col min-w-0">
                      <span
                        class="text-sm font-medium truncate"
                        :class="{ 'cursor-pointer hover:text-primary transition-colors': key.name }"
                        :title="key.name ? t('ui.clickToCopy') : ''"
                        data-testid="provider-key-name"
                        @click.stop="key.name && copyToClipboard(key.name)"
                      >{{ key.name || t('ui.unnamedKey') }}</span>
                      <div class="flex items-center gap-1">
                        <span class="text-[11px] font-mono text-muted-foreground">{{ key.api_key_masked || '••••••••' }}</span>
                        <IconButtons
                          :actions="[{ icon: Copy, title: t('ui.copyKey'), run: () => copyFullKey(key) }]"
                          button-class="h-4 w-4 shrink-0"
                          icon-class="w-2.5 h-2.5"
                        />
                      </div>
                    </div>

                    <div class="flex items-center gap-1 shrink-0">
                      <Badge
                        v-if="key.circuit_breaker_open"
                        variant="destructive"
                        class="text-[10px] px-1.5 py-0 shrink-0"
                        :title="t('lite.text767fcf61')"
                        data-testid="provider-key-circuit-badge"
                      >
                        {{ t('ui.circuitOpen') }}
                      </Badge>
                      <div
                        v-if="key.health_score !== undefined"
                        class="flex items-center gap-1 mr-1"
                        data-testid="provider-key-health"
                      >
                        <div class="w-10 h-1.5 bg-border rounded-full overflow-hidden">
                          <div
                            class="h-full transition-all duration-300"
                            :class="health(key).bar"
                            :style="{ width: `${health(key).percent}%` }"
                          />
                        </div>
                        <span
                          class="text-[10px] font-medium tabular-nums"
                          :class="health(key).text"
                        >{{ health(key).percent.toFixed(0) }}%</span>
                      </div>
                      <IconButtons
                        :actions="keyActions(key)"
                        button-class="h-7 w-7"
                        icon-class="w-3.5 h-3.5"
                      />
                    </div>
                  </div>

                  <div
                    v-if="keyPages > 1"
                    class="flex items-center justify-between px-4 py-3"
                  >
                    <span class="text-xs text-muted-foreground">
                      {{ t('ui.total76e547a') }} {{ keysTotal }} · {{ keyPage }} / {{ keyPages }}
                    </span>
                    <div class="flex gap-1">
                      <IconButtons
                        :actions="pageActions"
                        variant="outline"
                        button-class="h-7 w-7"
                        icon-class="h-3.5 w-3.5"
                      />
                    </div>
                  </div>
                </div>

                <div
                  v-else
                  class="py-12 text-center text-sm text-muted-foreground"
                >
                  {{ endpoints.length > 0 ? t('lite.text0e15befa') : t('lite.text8485b7f5') }}
                </div>
              </Card>

              <ModelsTab
                :key="`models-${provider.id}`"
                :provider="provider"
                :models="models"
                :endpoints="endpoints"
                :provider-keys="keys"
                :loading="loading.models"
                @edit-model="editingModel = $event; dialog = 'model'"
                @batch-assign="dialog = 'batch'"
                @refresh="refreshAll"
              />

              <ModelMappingTab
                ref="mappingTab"
                :key="`mapping-${provider.id}`"
                :provider="provider"
                :endpoints="endpoints"
                :provider-keys="keys"
                :models="models"
                :mapping-preview="mappingPreview"
                :loading="loading.preview"
                @refresh="refreshAll"
              />
            </div>
          </template>
        </Card>
      </div>
    </Transition>
  </Teleport>

  <component
    :is="activeDialog[0]"
    v-if="open && activeDialog"
    v-bind="activeDialog[1]"
  />
</template>

<script setup lang="ts">
import { computed, h, reactive, ref, watch, type Component, type FunctionalComponent } from 'vue'
import { ChevronLeft, ChevronRight, Copy, Edit, GitBranch, Loader2, Plus, Power, RefreshCw, Shield, Trash2, X } from 'lucide-vue-next'
import Badge from '@/components/ui/badge.vue'
import Button from '@/components/ui/button.vue'
import Card from '@/components/ui/card.vue'
import AlertDialog from '@/components/common/AlertDialog.vue'
import { useClipboard } from '@/composables/useClipboard'
import { useEscapeKey } from '@/composables/useEscapeKey'
import { useToast } from '@/composables/useToast'
import { useI18n } from '@/i18n'
import { parseApiError } from '@/utils/errorParser'
import { safeExternalWebUrl } from '@/utils/navigationSecurity'
import { formatApiFormat } from '@/api/endpoints/types/api-format'
import {
  API_FORMAT_ORDER, deleteEndpointKey, getProvider, getProviderEndpoints, getProviderKeysPage, getProviderMappingPreview,
  getProviderModels, recoverKeyHealth, revealEndpointKey, sortApiFormats, updateProviderKey,
  type EndpointAPIKey, type Model, type ProviderEndpoint, type ProviderMappingPreviewResponse, type ProviderWithEndpointsSummary,
} from '@/api/endpoints'
import BatchAssignModelsDialog from './BatchAssignModelsDialog.vue'
import EndpointFormDialog from './EndpointFormDialog.vue'
import FailoverRulesDialog from './FailoverRulesDialog.vue'
import KeyAllowedModelsEditDialog from './KeyAllowedModelsEditDialog.vue'
import KeyFormDialog from './KeyFormDialog.vue'
import ModelsTab from './provider-tabs/ModelsTab.vue'
import ModelMappingTab from './provider-tabs/ModelMappingTab.vue'
import ProviderModelFormDialog from './ProviderModelFormDialog.vue'

const props = defineProps<{
  providerId: string | null
  open: boolean
  initialProvider?: ProviderWithEndpointsSummary | null
}>()
const emit = defineEmits<{
  (e: 'update:open', value: boolean): void
  (e: 'edit', provider: ProviderWithEndpointsSummary): void
  (e: 'toggleStatus', provider: ProviderWithEndpointsSummary): void
  (e: 'refresh'): void
}>()

const { t, locale } = useI18n()
const { error: showError, success: showSuccess } = useToast()
const { copyToClipboard } = useClipboard()

const KEY_PAGE_SIZE = 4

type Resource = 'provider' | 'endpoints' | 'keys' | 'models' | 'preview'
type DialogName = 'endpoint' | 'key' | 'permissions' | 'deleteKey' | 'model' | 'batch' | 'failover'

const loading = reactive({ drawer: false, provider: false, endpoints: false, keys: false, models: false, preview: false })
const provider = ref<ProviderWithEndpointsSummary | null>(null)
const endpoints = ref<ProviderEndpoint[]>([])
const keys = ref<EndpointAPIKey[]>([])
const keysTotal = ref(0)
const keyPage = ref(1)
const models = ref<Model[]>([])
const mappingPreview = ref<ProviderMappingPreviewResponse | null>(null)

const dialog = ref<DialogName | null>(null)
const selectedKey = ref<EndpointAPIKey | null>(null)
const editingModel = ref<Model | null>(null)
const togglingKeyId = ref<string | null>(null)
const mappingTab = ref<InstanceType<typeof ModelMappingTab> | null>(null)
const revealedKeys = new Map<string, string>()

const website = computed(() => safeExternalWebUrl(provider.value?.website))
const keyPages = computed(() => Math.max(1, Math.ceil(keysTotal.value / KEY_PAGE_SIZE)))
const keyApiFormats = computed(() =>
  sortApiFormats([...new Set([...(provider.value?.api_formats || []), ...endpoints.value.map(e => e.api_format)])].filter(Boolean)))
const hasFailoverRules = computed(() => Object.values(provider.value?.failover_rules || {})
  .some(value => (Array.isArray(value) ? value.length > 0 : value === true || typeof value === 'number')))

const toggleLabel = (active: boolean) => (active ? t('ui.clickToDisable') : t('ui.clickToEnable'))
function health(key: EndpointAPIKey) {
  const score = Number(key.health_score ?? 0)
  const percent = Number.isFinite(score) ? Math.min(Math.max(score * 100, 0), 100) : 0
  const [bar, text] = score >= 0.8 ? ['bg-green-500', 'text-green-600']
    : score >= 0.5 ? ['bg-amber-500', 'text-amber-600'] : ['bg-destructive', 'text-destructive']
  return { percent, bar, text }
}

interface IconAction { icon: Component, title?: string, run: () => void, class?: string, disabled?: boolean, testid?: string }
const IconButtons: FunctionalComponent<{ actions: IconAction[], variant?: 'ghost' | 'outline', buttonClass?: string, iconClass?: string }> = props =>
  props.actions.map(action => h(Button, {
    variant: props.variant ?? 'ghost',
    size: 'icon' as const,
    class: [props.buttonClass, action.class],
    title: action.title,
    'aria-label': action.title,
    disabled: Boolean(action.disabled),
    'data-testid': action.testid,
    onClick: action.run,
  }, () => h(action.icon, { class: props.iconClass ?? 'w-4 h-4' })))

const headerActions = (p: ProviderWithEndpointsSummary): IconAction[] => [
  {
    icon: GitBranch,
    title: hasFailoverRules.value ? t('lite.text28b9ccf0') : t('lite.text226a1915'),
    class: hasFailoverRules.value ? 'text-orange-500 dark:text-orange-400' : '',
    run: () => (dialog.value = 'failover'),
  },
  { icon: Edit, title: t('ui.editProvider'), run: () => emit('edit', p) },
  { icon: Power, title: toggleLabel(p.is_active), testid: 'provider-toggle-active', run: () => emit('toggleStatus', p) },
  { icon: X, title: t('ui.close'), run: close },
]

const pageActions = computed((): IconAction[] => [
  { icon: ChevronLeft, disabled: loading.keys || keyPage.value <= 1, run: () => loadKeys(keyPage.value - 1) },
  { icon: ChevronRight, disabled: loading.keys || keyPage.value >= keyPages.value, run: () => loadKeys(keyPage.value + 1) },
])

function keyActions(key: EndpointAPIKey): IconAction[] {
  const recoverable = key.circuit_breaker_open || (key.consecutive_failures || 0) > 0 || (key.health_score ?? 1) < 1
  return [
    ...(recoverable ? [{ icon: RefreshCw, title: t('lite.text13812e70'), class: 'text-green-600', run: () => recoverKey(key) }] : []),
    { icon: Shield, title: t('guide.nav.concepts.modelPermission'), run: () => openKeyDialog('permissions', key) },
    { icon: Edit, title: t('ui.editKey'), run: () => openKeyDialog('key', key) },
    { icon: Power, title: toggleLabel(key.is_active), disabled: togglingKeyId.value === key.id, testid: 'provider-key-toggle-active', run: () => toggleKeyActive(key) },
    { icon: Trash2, title: t('ui.deleteKey'), run: () => openKeyDialog('deleteKey', key) },
  ]
}

const closeUnless = (open: boolean) => open || closeDialog()
/** The single child dialog currently shown, as [component, props-with-listeners]. */
const activeDialog = computed((): [Component, Record<string, unknown>] | null => {
  const p = provider.value
  if (!p || !dialog.value) return null
  const closable = { open: true, onClose: closeDialog, onSaved: refreshAll } // KeyForm / KeyAllowedModels contract
  const keyLabel = selectedKey.value?.api_key_masked || selectedKey.value?.name || ''
  const toggled = { open: true, providerId: p.id, providerName: p.name, 'onUpdate:open': closeUnless }
  const factories: Record<DialogName, () => [Component, Record<string, unknown>]> = {
    endpoint: () => [EndpointFormDialog, { modelValue: true, provider: p, endpoints: endpoints.value, 'onUpdate:modelValue': closeUnless, onEndpointCreated: refreshAll, onEndpointUpdated: refreshAll }],
    key: () => [KeyFormDialog, { ...closable, providerId: p.id, endpoint: endpoints.value[0] || null, editingKey: selectedKey.value, availableApiFormats: keyApiFormats.value }],
    permissions: () => [KeyAllowedModelsEditDialog, { ...closable, providerId: p.id, apiKey: selectedKey.value }],
    model: () => [ProviderModelFormDialog, { ...toggled, editingModel: editingModel.value, onSaved: () => { editingModel.value = null; return refreshAll() } }],
    batch: () => [BatchAssignModelsDialog, { ...toggled, onChanged: refreshAll }],
    failover: () => [FailoverRulesDialog, { open: true, provider: p, 'onUpdate:open': closeUnless, onSaved: refreshAll }],
    deleteKey: () => [AlertDialog, {
      modelValue: true,
      title: t('lite.text8017614a'),
      description: locale.value === 'en-US' ? `Delete key ${keyLabel}?` : `确定要删除密钥 ${keyLabel} 吗？`,
      confirmText: t('lite.text3755f56f'),
      cancelText: t('lite.text4d0b4688'),
      type: 'danger',
      'onUpdate:modelValue': closeUnless,
      onConfirm: confirmDeleteKey,
      onCancel: closeDialog,
    }],
  }
  return factories[dialog.value]()
})

const openKeyDialog = (name: DialogName, key: EndpointAPIKey | null) => ([selectedKey.value, dialog.value] = [key, name])
const closeDialog = () => (dialog.value = null)
const close = () => !dialog.value && !mappingTab.value?.dialogOpen && emit('update:open', false)

const fail = (error: unknown, fallback: string) => showError(parseApiError(error, fallback), t('lite.textb859c7be'))

/** Latest-request-wins loader per resource: stale responses (superseded or for another provider) are dropped. */
const requestSeq: Record<Resource, number> = { provider: 0, endpoints: 0, keys: 0, models: 0, preview: 0 }
async function load<T>(name: Resource, fetch: (id: string) => Promise<T>, apply: (value: T) => unknown, onError: (error: unknown) => void) {
  const providerId = props.providerId
  if (!providerId) return
  const seq = ++requestSeq[name]
  const stale = () => seq !== requestSeq[name] || props.providerId !== providerId
  loading[name] = true
  try {
    const value = await fetch(providerId)
    if (!stale()) await apply(value)
  } catch (error: unknown) {
    if (!stale()) onError(error)
  } finally {
    if (seq === requestSeq[name]) loading[name] = false
  }
}

const loadProvider = () => load('provider', getProvider, value => (provider.value = value), e => fail(e, t('ui.failedToLoad')))

const loadEndpoints = () => load('endpoints', getProviderEndpoints, items => {
  const rank = (format: string) => (API_FORMAT_ORDER.indexOf(format) + 1 || Number.MAX_SAFE_INTEGER)
  endpoints.value = [...items].sort((a, b) => rank(a.api_format) - rank(b.api_format))
}, error => {
  endpoints.value = []
  fail(error, t('ui.failedToLoadEndpoints'))
})

function loadKeys(page = keyPage.value): Promise<void> {
  return load('keys', id => getProviderKeysPage(id, { page, page_size: KEY_PAGE_SIZE }), async result => {
    const lastPage = Math.max(1, Math.ceil(result.total / result.page_size))
    // the requested page vanished (e.g. after deleting its last key): fall back to the last one
    if (result.keys.length === 0 && result.total > 0 && result.page > lastPage) return loadKeys(lastPage)
    keys.value = result.keys
    keysTotal.value = result.total
    keyPage.value = Math.min(result.page, lastPage)
  }, error => {
    keys.value = []
    keysTotal.value = 0
    fail(error, t('ui.failedToLoadKeys'))
  })
}

const loadModels = () => load('models', getProviderModels, value => (models.value = value), () => (models.value = []))
const loadPreview = () => load('preview', getProviderMappingPreview, value => (mappingPreview.value = value), () => (mappingPreview.value = null))

const loadAll = () => Promise.all([loadProvider(), loadEndpoints(), loadKeys(), loadModels(), loadPreview()])

async function refreshAll() {
  await loadAll()
  emit('refresh')
}

async function attempt(fallback: string, task: () => Promise<unknown>) {
  try {
    await task()
  } catch (error: unknown) {
    fail(error, fallback)
  }
}

const copyFullKey = (key: EndpointAPIKey) => attempt('获取密钥失败', async () => {
  const secret = revealedKeys.get(key.id) ?? (await revealEndpointKey(key.id)).api_key ?? ''
  revealedKeys.set(key.id, secret)
  copyToClipboard(secret)
})

const recoverKey = (key: EndpointAPIKey) => attempt('恢复密钥失败', async () => {
  await recoverKeyHealth(key.id)
  showSuccess(t('lite.text1d833d6c'))
  await refreshAll()
})

async function toggleKeyActive(key: EndpointAPIKey) {
  if (togglingKeyId.value) return
  togglingKeyId.value = key.id
  await attempt('操作失败', async () => {
    Object.assign(key, await updateProviderKey(key.id, { is_active: !key.is_active }))
    emit('refresh')
  })
  togglingKeyId.value = null
}

function confirmDeleteKey() {
  const key = selectedKey.value
  closeDialog()
  return key && attempt('删除密钥失败', async () => {
    await deleteEndpointKey(key.id)
    showSuccess(t('lite.text2789b049'))
    await refreshAll()
  })
}

let drawerSeq = 0
watch([() => props.providerId, () => props.open], async ([providerId, open]) => {
  const seq = ++drawerSeq
  revealedKeys.clear()
  dialog.value = null
  if (!open || !providerId) {
    for (const name of Object.keys(requestSeq) as Resource[]) {
      requestSeq[name]++
      loading[name] = false
    }
    loading.drawer = false
    return
  }
  loading.drawer = true
  keyPage.value = 1
  provider.value = props.initialProvider?.id === providerId ? props.initialProvider : null
  endpoints.value = keys.value = models.value = []
  keysTotal.value = 0
  mappingPreview.value = null
  try {
    await loadAll()
  } finally {
    if (seq === drawerSeq) loading.drawer = false
  }
}, { immediate: true })

useEscapeKey(() => {
  if (props.open) close()
}, { disableOnInput: true, once: false })
</script>


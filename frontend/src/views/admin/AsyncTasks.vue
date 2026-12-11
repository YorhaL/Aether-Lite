<template>
  <div class="space-y-6 pb-8">
    <div class="grid grid-cols-2 lg:grid-cols-4 gap-4">
      <Card
        v-for="card in statCards"
        :key="card.key"
        variant="default"
        class="p-4"
      >
        <div class="flex items-center gap-3">
          <div
            class="w-10 h-10 rounded-lg flex items-center justify-center"
            :class="card.iconBg"
          >
            <component
              :is="card.icon"
              class="w-5 h-5"
              :class="[card.iconClass, card.spin ? 'animate-spin' : '']"
            />
          </div>
          <div>
            <p class="text-2xl font-bold">
              {{ card.value }}
            </p>
            <p class="text-xs text-muted-foreground">
              {{ card.label }}
            </p>
          </div>
        </div>
      </Card>
    </div>

    <ResponsiveDataTable
      :title="t('lite.texta69c7932')"
      :columns="columns"
      :rows="tasks"
      row-key="id"
      table-class="min-w-[720px]"
      row-class="hover:bg-muted/50"
      mobile-row-class="active:bg-muted/50"
      :loading="loading && !tasks.length"
      :empty="!tasks.length"
      breakpoint="md"
      clickable
      @row-click="openTaskDetail"
    >
      <template #actions>
        <Select v-model="filterStatus">
          <SelectTrigger class="w-28 h-8 text-xs border-border/60">
            <SelectValue :placeholder="t('lite.text62e951a6')" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="all">
              {{ t('lite.text1a4c26d9') }}
            </SelectItem>
            <SelectItem
              v-for="status in STATUSES"
              :key="status"
              :value="status"
            >
              {{ statusLabel(status) }}
            </SelectItem>
          </SelectContent>
        </Select>
        <Input
          v-model="filterTaskKey"
          type="text"
          :placeholder="t('lite.text859253af')"
          class="w-32 h-8 text-xs"
        />
        <Button
          variant="ghost"
          size="icon"
          class="h-8 w-8"
          :disabled="loading"
          @click="fetchTasks"
        >
          <RefreshCw
            class="w-3.5 h-3.5"
            :class="{ 'animate-spin': loading }"
          />
        </Button>
      </template>

      <template #loading>
        <div class="p-8 text-center">
          <Loader2 class="w-8 h-8 animate-spin mx-auto text-muted-foreground" />
          <p class="mt-2 text-sm text-muted-foreground">
            {{ t('lite.text514c33af') }}
          </p>
        </div>
      </template>

      <template #empty>
        <div class="p-8 text-center">
          <Zap class="w-12 h-12 mx-auto text-muted-foreground/50" />
          <p class="mt-2 text-sm text-muted-foreground">
            {{ t('lite.text014767ba') }}
          </p>
        </div>
      </template>

      <template #cell-task="{ row: task }">
        <div class="space-y-1 min-w-0">
          <span class="font-medium text-sm font-mono truncate block">{{ task.task_key }}</span>
          <p class="text-xs text-muted-foreground truncate">
            {{ kindLabel(task.kind) }} · {{ task.trigger }}
          </p>
        </div>
      </template>

      <template #cell-status="{ row: task }">
        <div class="space-y-1">
          <Badge :variant="statusVariant(task.status)">
            {{ statusLabel(task.status) }}
          </Badge>
          <ProgressBar
            v-if="showProgress(task)"
            :percent="task.progress_percent"
          />
        </div>
      </template>

      <template #cell-attempt="{ row: task }">
        <div class="flex items-center gap-1 text-xs text-muted-foreground">
          <Timer class="w-3 h-3" />
          <span>{{ task.attempt }}/{{ task.max_attempts }}</span>
        </div>
      </template>

      <template #cell-time="{ row: task }">
        <div class="text-xs space-y-0.5">
          <div class="flex items-center gap-1.5 text-muted-foreground">
            <Clock class="w-3 h-3" />
            <span>{{ formatDate(task.created_at) }}</span>
          </div>
          <div
            v-if="task.finished_at"
            class="flex items-center gap-1.5 text-green-600 dark:text-green-400"
          >
            <CheckCircle class="w-3 h-3" />
            <span>{{ formatDate(task.finished_at) }}</span>
          </div>
        </div>
      </template>

      <template #cell-actions="{ row: task, mobile }">
        <Button
          v-if="mobile && canCancel(task)"
          variant="outline"
          size="sm"
          class="h-7 text-xs text-red-500 border-red-200 hover:bg-red-50"
          @click.stop="cancelTask(task)"
        >
          <XCircle class="w-3.5 h-3.5 mr-1" /> {{ t('lite.text4d0b4688') }}
        </Button>
        <Button
          v-else-if="!mobile"
          variant="ghost"
          size="icon"
          class="h-7 w-7"
          :title="t('lite.textb19fb2fe')"
          @click.stop="openTaskDetail(task)"
        >
          <Eye class="w-4 h-4" />
        </Button>
      </template>

      <template #pagination>
        <Pagination
          v-if="total > 0"
          :current="currentPage"
          :total="total"
          :page-size="pageSize"
          cache-key="async-tasks-page-size"
          @update:current="goToPage"
          @update:page-size="handlePageSizeChange"
        />
      </template>
    </ResponsiveDataTable>

    <Teleport to="body">
      <Transition name="drawer">
        <div
          v-if="selectedTask"
          class="fixed inset-0 z-50 flex justify-end"
          @click.self="closeDetail"
        >
          <div
            class="absolute inset-0 bg-black/30 backdrop-blur-sm"
            @click="closeDetail"
          />
          <Card class="relative h-full w-full sm:w-[720px] sm:max-w-[90vw] rounded-none shadow-2xl flex flex-col">
            <div class="sticky top-0 z-10 bg-background border-b px-3 sm:px-6 py-3 sm:py-4 flex-shrink-0">
              <div class="flex items-center justify-between gap-4 mb-3">
                <div class="flex items-center gap-3 flex-wrap min-w-0">
                  <h3 class="text-lg font-semibold">
                    {{ t('lite.textb19fb2fe') }}
                  </h3>
                  <span class="text-sm font-mono text-muted-foreground bg-muted px-2 py-0.5 rounded truncate">
                    {{ selectedTask.task_key }}
                  </span>
                  <Badge :variant="statusVariant(selectedTask.status)">
                    {{ statusLabel(selectedTask.status) }}
                  </Badge>
                </div>
                <div class="flex items-center gap-1 shrink-0">
                  <Button
                    variant="ghost"
                    size="icon"
                    class="h-8 w-8"
                    :class="{ 'text-primary': detailAutoRefresh }"
                    :title="detailAutoRefresh ? t('lite.text97f63803') : t('lite.texta06ec778')"
                    @click="toggleDetailAutoRefresh"
                  >
                    <RefreshCw
                      class="w-4 h-4"
                      :class="{ 'animate-spin': detailAutoRefresh }"
                    />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon"
                    class="h-8 w-8"
                    :title="t('lite.text6c14bd7f')"
                    @click="closeDetail"
                  >
                    <X class="w-4 h-4" />
                  </Button>
                </div>
              </div>
              <div class="flex items-center flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
                <span class="font-mono">{{ selectedTask.id }}</span>
                <span class="opacity-40">|</span>
                <span>{{ formatDateFull(selectedTask.created_at) }}</span>
                <template v-if="selectedTask.created_by">
                  <span class="opacity-40">|</span>
                  <span>{{ t('lite.textf99382e3') }}: {{ selectedTask.created_by }}</span>
                </template>
              </div>
              <ProgressBar
                v-if="showProgress(selectedTask)"
                class="mt-3"
                :percent="selectedTask.progress_percent"
              />
            </div>

            <div class="flex-1 min-h-0 overflow-y-auto px-3 sm:px-6 py-3 sm:py-4 space-y-5">
              <div
                v-if="selectedTask.error_message"
                class="p-3 bg-red-50 dark:bg-red-900/20 rounded-lg border border-red-200 dark:border-red-800 flex items-start gap-2"
              >
                <AlertCircle class="w-4 h-4 text-red-500 shrink-0 mt-0.5" />
                <p class="text-sm text-red-600 dark:text-red-400">
                  {{ t('lite.text33c0874e') }} <span class="font-mono">{{ selectedTask.error_message }}</span>
                </p>
              </div>

              <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
                <div
                  v-for="fact in detailFacts"
                  :key="fact.label"
                  class="p-3 bg-muted/30 rounded-lg"
                >
                  <p class="text-xs text-muted-foreground mb-0.5">
                    {{ fact.label }}
                  </p>
                  <p class="text-sm font-medium break-words">
                    {{ fact.value }}
                  </p>
                </div>
              </div>

              <div
                v-for="block in jsonBlocks"
                :key="block.label"
                class="space-y-2"
              >
                <div class="flex items-center justify-between">
                  <h4 class="text-xs font-medium text-muted-foreground uppercase tracking-wide">
                    {{ block.label }}
                  </h4>
                  <Button
                    variant="outline"
                    size="sm"
                    class="h-6 px-2 text-xs"
                    @click="copyToClipboard(block.text)"
                  >
                    <Copy class="w-3 h-3 mr-1" /> {{ t('lite.text4edd1d00') }}
                  </Button>
                </div>
                <pre class="p-3 bg-muted/50 rounded-lg border border-border/60 text-xs font-mono whitespace-pre-wrap break-all max-h-64 overflow-y-auto">{{ block.text }}</pre>
              </div>

              <div class="space-y-2">
                <h4 class="text-xs font-medium text-muted-foreground uppercase tracking-wide">
                  {{ t('lite.text550e3280') }}
                </h4>
                <p
                  v-if="!selectedTask.events.length"
                  class="text-sm text-muted-foreground"
                >
                  {{ t('lite.textfad64b34') }}
                </p>
                <ol
                  v-else
                  class="space-y-2 border-l border-border/60 pl-4"
                >
                  <li
                    v-for="event in selectedTask.events"
                    :key="event.id"
                    class="text-sm"
                  >
                    <div class="flex items-center gap-2">
                      <span class="font-mono">{{ event.event_type }}</span>
                      <span class="text-xs text-muted-foreground">{{ formatDateFull(event.created_at) }}</span>
                    </div>
                    <pre
                      v-if="event.payload !== null"
                      class="mt-1 text-xs font-mono text-muted-foreground whitespace-pre-wrap break-all"
                    >{{ formatJson(event.payload) }}</pre>
                  </li>
                </ol>
              </div>
            </div>

            <div
              v-if="canCancel(selectedTask)"
              class="border-t px-3 sm:px-6 py-3 flex justify-end"
            >
              <Button
                variant="destructive"
                @click="cancelTask(selectedTask)"
              >
                <XCircle class="w-4 h-4 mr-1" /> {{ t('lite.textd258a63c') }}
              </Button>
            </div>
          </Card>
        </div>
      </Transition>
    </Teleport>
  </div>
</template>

<script setup lang="ts">
import { computed, defineComponent, h, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import {
  tasksApi,
  type BackgroundTaskKind,
  type BackgroundTaskStatus,
  type TaskRunDetail,
  type TaskRunSummary,
  type TaskStats,
} from '@/api/async-tasks'
import { useToast } from '@/composables/useToast'
import { useClipboard } from '@/composables/useClipboard'
import { useI18n } from '@/i18n'
import {
  Badge,
  Button,
  Card,
  Input,
  Pagination,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui'
import ResponsiveDataTable, { type DataColumn } from '@/components/common/ResponsiveDataTable.vue'
import {
  AlertCircle,
  Calendar,
  CheckCircle,
  Clock,
  Copy,
  Eye,
  Loader2,
  RefreshCw,
  Timer,
  X,
  XCircle,
  Zap,
} from 'lucide-vue-next'
import { useAuthStore } from '@/stores/auth'
import { parseApiError } from '@/utils/errorParser'
import { log } from '@/utils/logger'

const STATUSES: BackgroundTaskStatus[] = ['queued', 'running', 'retrying', 'succeeded', 'failed', 'cancelled', 'skipped']
const ACTIVE_STATUSES = new Set<BackgroundTaskStatus>(['queued', 'running', 'retrying'])
const REFRESH_INTERVAL_MS = 5000

const authStore = useAuthStore()
const { toast } = useToast()
const { t } = useI18n()
const { copyToClipboard } = useClipboard()

const STATUS_LABELS = {
  queued: 'lite.text4dcbbcfa',
  running: 'lite.text59424970',
  retrying: 'lite.textb7801301',
  succeeded: 'lite.text51991a5d',
  failed: 'lite.text3e3c8068',
  cancelled: 'lite.texta5ffdc95',
  skipped: 'lite.text9f38afd4',
} as const satisfies Record<BackgroundTaskStatus, string>
const KIND_LABELS = {
  scheduled: 'lite.text4c02a6f3',
  daemon: 'lite.text08a4dc38',
  on_demand: 'lite.text74b0d112',
  fire_and_forget: 'lite.textb64a98c6',
} as const satisfies Record<BackgroundTaskKind, string>

const ProgressBar = defineComponent({
  props: { percent: { type: Number, required: true } },
  setup: (props) => () => h('div', { class: 'flex items-center gap-2' }, [
    h('div', { class: 'flex-1 h-1.5 bg-muted rounded-full overflow-hidden' }, [
      h('div', { class: 'h-full bg-primary transition-all', style: { width: `${props.percent}%` } }),
    ]),
    h('span', { class: 'text-xs text-muted-foreground tabular-nums' }, `${props.percent}%`),
  ]),
})

const columns = computed<DataColumn[]>(() => [
  { key: 'task', label: t('lite.text3172b317'), headerClass: 'w-[35%]', mobile: 'title' },
  { key: 'status', label: t('lite.text62e951a6'), headerClass: 'w-[18%]', mobile: 'badge' },
  { key: 'attempt', label: t('lite.text3fd5249d'), headerClass: 'w-[12%]', mobile: 'meta' },
  { key: 'time', label: t('lite.text89b4aa63'), headerClass: 'w-[25%]', mobile: 'meta' },
  { key: 'actions', label: t('lite.textf3ea6d34'), headerClass: 'w-[10%] text-center', cellClass: 'text-center', mobile: 'actions' },
])

const loading = ref(false)
const tasks = ref<TaskRunSummary[]>([])
const stats = ref<TaskStats | null>(null)
const total = ref(0)
const currentPage = ref(1)
const pageSize = ref(20)
const filterStatus = ref<BackgroundTaskStatus | 'all'>('all')
const filterTaskKey = ref('')
const selectedTask = shallowRef<TaskRunDetail | null>(null)
const detailAutoRefresh = ref(false)
const isPageVisible = ref(typeof document === 'undefined' ? true : !document.hidden)
let overviewRefreshInFlight = false

const statCards = computed(() => [
  { key: 'total', icon: Zap, iconBg: 'bg-primary/10', iconClass: 'text-primary', spin: false, value: stats.value?.total ?? '-', label: t('lite.text3be5a57c') },
  { key: 'running', icon: Loader2, iconBg: 'bg-blue-500/10', iconClass: 'text-blue-500', spin: (stats.value?.running_count ?? 0) > 0, value: stats.value?.running_count ?? '-', label: t('lite.text59424970') },
  { key: 'succeeded', icon: CheckCircle, iconBg: 'bg-green-500/10', iconClass: 'text-green-500', spin: false, value: stats.value?.by_status.succeeded ?? 0, label: t('lite.text51991a5d') },
  { key: 'registered', icon: Calendar, iconBg: 'bg-amber-500/10', iconClass: 'text-amber-500', spin: false, value: stats.value?.registered_tasks ?? '-', label: t('lite.text95e31fb7') },
])

const detailFacts = computed(() => {
  const task = selectedTask.value
  if (!task) return []
  return [
    { label: t('lite.texte4e46c72'), value: kindLabel(task.kind) },
    { label: t('lite.textf67f1852'), value: task.trigger },
    { label: t('lite.text3fd5249d'), value: `${task.attempt}/${task.max_attempts}` },
    {
      label: t('lite.texta9704e19'),
      value: task.started_at && task.finished_at ? formatDuration(task.started_at, task.finished_at) : '-',
    },
  ]
})

const jsonBlocks = computed(() => {
  const task = selectedTask.value
  if (!task) return []
  const blocks: { label: string, value: unknown }[] = [
    { label: t('lite.text749d7652'), value: task.payload },
    { label: t('lite.text0a2c91ce'), value: task.result },
  ]
  return blocks
    .filter((block) => block.value !== null)
    .map((block) => ({ label: block.label, text: formatJson(block.value) }))
})

function statusLabel(status: BackgroundTaskStatus) {
  return t(STATUS_LABELS[status])
}

function kindLabel(kind: BackgroundTaskKind) {
  return t(KIND_LABELS[kind])
}

function statusVariant(status: BackgroundTaskStatus): 'default' | 'secondary' | 'destructive' | 'outline' {
  if (status === 'succeeded') return 'default'
  if (status === 'failed') return 'destructive'
  return status === 'cancelled' ? 'outline' : 'secondary'
}

const isActive = (task: { status: BackgroundTaskStatus }) => ACTIVE_STATUSES.has(task.status)
const showProgress = (task: TaskRunSummary | TaskRunDetail) => isActive(task) && task.progress_percent > 0
const canCancel = (task: TaskRunSummary | TaskRunDetail) =>
  authStore.canOperateAdmin && isActive(task) && !task.cancel_requested

function showTaskError(title: string, error: unknown) {
  toast({ title, description: parseApiError(error, title), variant: 'destructive' })
}

async function fetchTasks() {
  loading.value = true
  try {
    const page = await tasksApi.list({
      status: filterStatus.value === 'all' ? undefined : filterStatus.value,
      task_key: filterTaskKey.value || undefined,
      limit: pageSize.value,
      offset: (currentPage.value - 1) * pageSize.value,
    })
    tasks.value = page.items
    total.value = page.total
  } catch (error: unknown) {
    showTaskError(t('lite.textbae2e0dc'), error)
  } finally {
    loading.value = false
  }
}

async function fetchStats() {
  try {
    stats.value = await tasksApi.stats()
  } catch (error) {
    log.error('Failed to fetch task stats', error)
  }
}

async function refreshOverview() {
  if (overviewRefreshInFlight) return
  overviewRefreshInFlight = true
  try {
    await Promise.all([fetchTasks(), fetchStats()])
  } finally {
    overviewRefreshInFlight = false
  }
}

async function openTaskDetail(task: TaskRunSummary) {
  try {
    selectedTask.value = await tasksApi.get(task.id)
  } catch (error: unknown) {
    showTaskError(t('lite.text3ba91922'), error)
  }
}

async function refreshTaskDetail() {
  if (!selectedTask.value) return
  try {
    selectedTask.value = await tasksApi.get(selectedTask.value.id)
  } catch (error: unknown) {
    showTaskError(t('lite.textbe6ff1fb'), error)
  }
}

let detailRefreshTimer: ReturnType<typeof setInterval> | null = null

function startDetailAutoRefresh() {
  if (!isPageVisible.value || detailRefreshTimer) return
  void refreshTaskDetail()
  detailRefreshTimer = setInterval(() => void refreshTaskDetail(), REFRESH_INTERVAL_MS)
}

function pauseDetailAutoRefresh() {
  if (detailRefreshTimer) clearInterval(detailRefreshTimer)
  detailRefreshTimer = null
}

function toggleDetailAutoRefresh() {
  detailAutoRefresh.value = !detailAutoRefresh.value
  if (detailAutoRefresh.value) startDetailAutoRefresh()
  else pauseDetailAutoRefresh()
}

function closeDetail() {
  pauseDetailAutoRefresh()
  detailAutoRefresh.value = false
  selectedTask.value = null
}

async function cancelTask(task: TaskRunSummary | TaskRunDetail) {
  if (!confirm(t('lite.text054940c9'))) return
  try {
    await tasksApi.cancel(task.id)
    toast({ title: t('lite.textc7c89760') })
    if (selectedTask.value?.id === task.id) await refreshTaskDetail()
    await refreshOverview()
  } catch (error: unknown) {
    showTaskError(t('lite.text4b7697e1'), error)
  }
}

function formatDate(value: string | null): string {
  if (!value) return '-'
  return new Date(value).toLocaleString('zh-CN', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
}

function formatDateFull(value: string | null): string {
  if (!value) return '-'
  return new Date(value).toLocaleString('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit' })
}

function formatDuration(start: string, end: string): string {
  const seconds = Math.max(0, (new Date(end).getTime() - new Date(start).getTime()) / 1000)
  if (seconds < 60) return `${seconds.toFixed(0)}s`
  return `${Math.floor(seconds / 60)}m${Math.floor(seconds % 60)}s`
}

function formatJson(value: unknown): string {
  return JSON.stringify(value, null, 2)
}

function goToPage(page: number) {
  currentPage.value = page
  void fetchTasks()
}

function handlePageSizeChange(size: number) {
  pageSize.value = size
  currentPage.value = 1
  void fetchTasks()
}

let filterTimeout: number | undefined
watch(filterStatus, () => {
  currentPage.value = 1
  void fetchTasks()
})
watch(filterTaskKey, () => {
  clearTimeout(filterTimeout)
  filterTimeout = window.setTimeout(() => {
    currentPage.value = 1
    void fetchTasks()
  }, 400)
})

const hasActiveTasks = computed(() => tasks.value.some(isActive))
let overviewRefreshTimer: ReturnType<typeof setInterval> | null = null

function startOverviewRefresh() {
  if (!isPageVisible.value || overviewRefreshTimer) return
  overviewRefreshTimer = setInterval(() => {
    if (!loading.value) void refreshOverview()
  }, REFRESH_INTERVAL_MS)
}

function stopOverviewRefresh() {
  if (overviewRefreshTimer) clearInterval(overviewRefreshTimer)
  overviewRefreshTimer = null
}

watch(hasActiveTasks, (active) => {
  if (active) startOverviewRefresh()
  else stopOverviewRefresh()
}, { immediate: true })

function handleVisibilityChange() {
  isPageVisible.value = !document.hidden
  if (!isPageVisible.value) {
    stopOverviewRefresh()
    pauseDetailAutoRefresh()
    return
  }
  if (hasActiveTasks.value) startOverviewRefresh()
  if (detailAutoRefresh.value && selectedTask.value) startDetailAutoRefresh()
}

onMounted(() => {
  document.addEventListener('visibilitychange', handleVisibilityChange)
  void refreshOverview()
})

onUnmounted(() => {
  document.removeEventListener('visibilitychange', handleVisibilityChange)
  stopOverviewRefresh()
  pauseDetailAutoRefresh()
  clearTimeout(filterTimeout)
})
</script>

<style scoped>
.drawer-enter-active,
.drawer-leave-active {
  transition: all 0.3s ease;
}
.drawer-enter-active > div:first-child,
.drawer-leave-active > div:first-child {
  transition: opacity 0.3s ease;
}
.drawer-enter-active > div:last-child,
.drawer-leave-active > div:last-child {
  transition: transform 0.3s ease;
}
.drawer-enter-from,
.drawer-leave-to {
  opacity: 0;
}
.drawer-enter-from > div:last-child,
.drawer-leave-to > div:last-child {
  transform: translateX(100%);
}
</style>

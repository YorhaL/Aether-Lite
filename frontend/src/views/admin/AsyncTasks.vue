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

    <ResponsiveTableLayout
      :title="t('lite.text6598e011')"
      :loading="loading && !tasks.length"
      :empty="!tasks.length"
      breakpoint="md"
      desktop-class="overflow-x-auto"
      mobile-class="divide-y divide-border/60"
    >
      <template #actions>
        <Select v-model="filterStatus">
          <SelectTrigger class="w-28 h-8 text-xs border-border/60">
            <SelectValue :placeholder="t('lite.text62e951a6')" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem
              v-for="opt in STATUS_FILTER_OPTIONS"
              :key="opt.value"
              :value="opt.value"
            >
              {{ t(opt.labelKey) }}
            </SelectItem>
          </SelectContent>
        </Select>
        <Input
          v-model="filterModel"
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
            {{ t('lite.text7e129903') }}
          </p>
        </div>
      </template>

      <template #desktop>
        <Table class="min-w-[760px]">
          <TableHeader>
            <TableRow>
              <TableHead class="w-[25%]">
                {{ t('lite.text3172b317') }}
              </TableHead>
              <TableHead class="w-[15%]">
                {{ isAdmin ? '用户/Provider' : 'Provider' }}
              </TableHead>
              <TableHead class="w-[12%]">
                {{ t('lite.text62e951a6') }}
              </TableHead>
              <TableHead class="w-[10%]">
                {{ t('lite.text749d7652') }}
              </TableHead>
              <TableHead class="w-[15%]">
                {{ t('lite.text89b4aa63') }}
              </TableHead>
              <TableHead class="w-[8%] text-center">
                {{ t('lite.textf3ea6d34') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="task in tasks"
              :key="task.id"
              class="cursor-pointer hover:bg-muted/50"
              @click="openTaskDetail(task)"
            >
              <TableCell>
                <div class="space-y-1">
                  <span class="font-medium text-sm truncate block">{{ displayTaskName(task) }}</span>
                  <p
                    class="text-xs text-muted-foreground truncate max-w-[280px]"
                    :title="displayTaskDescription(task)"
                  >
                    {{ displayTaskDescription(task) }}
                  </p>
                </div>
              </TableCell>
              <TableCell>
                <div class="space-y-0.5 text-sm">
                  <div
                    v-if="isAdmin"
                    class="flex items-center gap-1.5"
                  >
                    <User class="w-3 h-3 text-muted-foreground" />
                    <span class="truncate max-w-[100px]">{{ task.username }}</span>
                  </div>
                  <div class="flex items-center gap-1.5 text-muted-foreground">
                    <Server class="w-3 h-3" />
                    <span class="truncate max-w-[100px]">{{ displayTaskSource(task) }}</span>
                  </div>
                </div>
              </TableCell>
              <TableCell>
                <div class="flex flex-col items-start gap-1">
                  <Badge
                    :variant="getStatusVariant(task.status)"
                    class="text-xs"
                  >
                    {{ getStatusLabel(task.status) }}
                  </Badge>
                  <div
                    v-if="task.progress_percent > 0 && isRunningStatus(task.status)"
                    class="w-full flex items-center gap-2"
                  >
                    <div class="flex-1 h-1.5 bg-muted rounded-full overflow-hidden">
                      <div
                        class="h-full bg-primary transition-all"
                        :style="{ width: `${task.progress_percent}%` }"
                      />
                    </div>
                    <span class="text-xs text-muted-foreground">{{ task.progress_percent }}%</span>
                  </div>
                </div>
              </TableCell>
              <TableCell>
                <div
                  v-if="task.duration_seconds || task.attempt"
                  class="flex items-center gap-1 text-xs text-muted-foreground"
                >
                  <Timer class="w-3 h-3" />
                  <span>{{ formatTaskAttempt(task) }}</span>
                </div>
              </TableCell>
              <TableCell>
                <div class="text-xs space-y-0.5">
                  <div class="flex items-center gap-1.5 text-muted-foreground">
                    <Clock class="w-3 h-3" />
                    <span>{{ formatDate(task.created_at) }}</span>
                  </div>
                  <div
                    v-if="finishTime(task)"
                    class="flex items-center gap-1.5 text-green-600 dark:text-green-400"
                  >
                    <CheckCircle class="w-3 h-3" />
                    <span>{{ formatDate(finishTime(task)) }}</span>
                  </div>
                </div>
              </TableCell>
              <TableCell class="text-center">
                <Button
                  variant="ghost"
                  size="icon"
                  class="h-7 w-7"
                  :title="t('lite.textb19fb2fe')"
                  @click.stop="openTaskDetail(task)"
                >
                  <Eye class="w-4 h-4" />
                </Button>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </template>

      <template #mobile>
        <div
          v-for="task in tasks"
          :key="`m-${task.id}`"
          class="p-4 space-y-3 hover:bg-muted/30 cursor-pointer active:bg-muted/50 transition-colors"
          @click="openTaskDetail(task)"
        >
          <div class="flex items-start justify-between gap-2">
            <span class="font-medium text-sm truncate flex-1">{{ displayTaskName(task) }}</span>
            <Badge
              :variant="getStatusVariant(task.status)"
              class="text-xs shrink-0"
            >
              {{ getStatusLabel(task.status) }}
            </Badge>
          </div>

          <div
            v-if="task.progress_percent > 0 && isRunningStatus(task.status)"
            class="space-y-1"
          >
            <div class="h-1.5 bg-muted rounded-full overflow-hidden">
              <div
                class="h-full bg-primary transition-all"
                :style="{ width: `${task.progress_percent}%` }"
              />
            </div>
            <p class="text-xs text-muted-foreground text-right">
              {{ task.progress_percent }}%
            </p>
          </div>

          <p class="text-sm text-muted-foreground line-clamp-2">
            {{ displayTaskDescription(task) }}
          </p>

          <div class="grid grid-cols-2 gap-2 text-xs text-muted-foreground">
            <div
              v-if="isAdmin"
              class="flex items-center gap-1.5"
            >
              <User class="w-3 h-3" />
              <span class="truncate">{{ task.username }}</span>
            </div>
            <div class="flex items-center gap-1.5">
              <Server class="w-3 h-3" />
              <span class="truncate">{{ displayTaskSource(task) }}</span>
            </div>
            <div class="flex items-center gap-1.5">
              <Clock class="w-3 h-3" />
              <span>{{ formatDate(task.created_at) }}</span>
            </div>
            <div
              v-if="task.duration_seconds || task.attempt"
              class="flex items-center gap-1.5"
            >
              <Timer class="w-3 h-3" />
              <span>{{ formatTaskAttempt(task) }}</span>
            </div>
          </div>

          <div
            v-if="authStore.canOperateAdmin && isRunningStatus(task.status)"
            class="flex justify-end gap-2"
          >
            <Button
              variant="outline"
              size="sm"
              class="h-7 text-xs text-red-500 border-red-200 hover:bg-red-50"
              @click.stop="cancelTask(task)"
            >
              <XCircle class="w-3.5 h-3.5 mr-1" /> {{ t('lite.text4d0b4688') }}
            </Button>
          </div>
        </div>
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
    </ResponsiveTableLayout>

    <Teleport to="body">
      <Transition name="drawer">
        <div
          v-if="showDetail && selectedTask"
          class="fixed inset-0 z-50 flex justify-end"
          @click.self="closeDetail"
        >
          <div
            class="absolute inset-0 bg-black/30 backdrop-blur-sm"
            @click="closeDetail"
          />
          <Card class="relative h-full w-full sm:w-[800px] sm:max-w-[90vw] rounded-none shadow-2xl flex flex-col">
            <div class="sticky top-0 z-10 bg-background border-b px-3 sm:px-6 py-3 sm:py-4 flex-shrink-0">
              <div class="flex items-center justify-between gap-4 mb-3">
                <div class="flex items-center gap-3 flex-wrap">
                  <h3 class="text-lg font-semibold">
                    {{ t('lite.textb19fb2fe') }}
                  </h3>
                  <span class="text-sm font-mono text-muted-foreground bg-muted px-2 py-0.5 rounded">
                    {{ displayTaskName(selectedTask) }}
                  </span>
                  <Badge :variant="getStatusVariant(selectedTask.status)">
                    {{ getStatusLabel(selectedTask.status) }}
                  </Badge>
                </div>
                <div class="flex items-center gap-1 shrink-0">
                  <Button
                    variant="ghost"
                    size="icon"
                    class="h-8 w-8"
                    :class="{ 'text-primary': detailAutoRefresh }"
                    :title="detailAutoRefresh ? '停止自动刷新' : '开启自动刷新（每5秒）'"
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
                <span class="flex items-center gap-1">
                  <span class="font-medium text-foreground">ID:</span>
                  <span class="font-mono">{{ selectedTask.id.slice(0, 8) }}...</span>
                </span>
                <span class="opacity-40">|</span>
                <span>{{ formatDateFull(selectedTask.created_at) }}</span>
                <template v-if="isAdmin">
                  <span class="opacity-40">|</span>
                  <span>{{ t('lite.text527ad151') }} {{ selectedTask.username }}</span>
                </template>
                <span class="opacity-40">|</span>
                <span>{{ displayTaskSource(selectedTask) }}</span>
              </div>
              <div
                v-if="selectedTask.progress_percent > 0 && isRunningStatus(selectedTask.status)"
                class="mt-3"
              >
                <div class="flex items-center gap-3">
                  <div class="flex-1 h-2 bg-muted rounded-full overflow-hidden">
                    <div
                      class="h-full bg-primary transition-all"
                      :style="{ width: `${selectedTask.progress_percent}%` }"
                    />
                  </div>
                  <span class="text-xs text-muted-foreground font-medium">{{ selectedTask.progress_percent }}%</span>
                </div>
                <p
                  v-if="selectedTask.progress_message"
                  class="text-xs text-muted-foreground mt-1"
                >
                  {{ selectedTask.progress_message }}
                </p>
              </div>
            </div>

            <div class="flex-1 min-h-0 overflow-y-auto px-3 sm:px-6 py-3 sm:py-4 space-y-5">
              <div
                v-if="selectedTask.error_message"
                class="p-3 bg-red-50 dark:bg-red-900/20 rounded-lg border border-red-200 dark:border-red-800 flex items-start gap-2"
              >
                <AlertCircle class="w-4 h-4 text-red-500 shrink-0 mt-0.5" />
                <div>
                  <p
                    v-if="selectedTask.error_code"
                    class="text-xs font-medium text-red-600 dark:text-red-400 mb-1"
                  >
                    {{ t('lite.text33c0874e') }} {{ selectedTask.error_code }}
                  </p>
                  <p class="text-sm text-red-600 dark:text-red-400">
                    {{ selectedTask.error_message }}
                  </p>
                </div>
              </div>

              <div class="space-y-2">
                <div class="flex items-center justify-between">
                  <h4 class="text-xs font-medium text-muted-foreground uppercase tracking-wide">
                    Prompt
                  </h4>
                  <Button
                    variant="outline"
                    size="sm"
                    class="h-6 px-2 text-xs"
                    @click="copyToClipboard(displayTaskDescription(selectedTask))"
                  >
                    <Copy class="w-3 h-3 mr-1" /> {{ t('lite.text4edd1d00') }}
                  </Button>
                </div>
                <div class="p-3 bg-muted/50 rounded-lg border border-border/60 text-sm whitespace-pre-wrap break-words max-h-32 overflow-y-auto leading-relaxed">
                  {{ displayTaskDescription(selectedTask) }}
                </div>
              </div>

              <div class="space-y-2">
                <h4 class="text-xs font-medium text-muted-foreground uppercase tracking-wide">
                  {{ t('lite.text141ab8da') }}
                </h4>
                <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
                  <div
                    v-for="metric in detailExecutionMetrics"
                    :key="metric.label"
                    class="p-3 bg-muted/30 rounded-lg"
                  >
                    <p class="text-xs text-muted-foreground mb-0.5">
                      {{ metric.label }}
                    </p>
                    <p class="text-sm font-medium">
                      {{ metric.value }}
                    </p>
                  </div>
                </div>
              </div>

              <div class="space-y-2">
                <h4 class="text-xs font-medium text-muted-foreground uppercase tracking-wide">
                  {{ t('lite.text2be90408') }}
                </h4>
                <div class="flex items-center gap-1 text-sm font-medium">
                  <span>{{ formatTimeWithMs(selectedTask.created_at) }}</span>
                  <span class="time-arrow-container">
                    <span
                      v-if="finishTime(selectedTask)"
                      class="time-duration"
                    >+{{ calcDuration(selectedTask.created_at, finishTime(selectedTask) || selectedTask.created_at) }}</span>
                    <span class="time-arrow">→</span>
                  </span>
                  <span v-if="finishTime(selectedTask)">{{ formatTimeWithMs(finishTime(selectedTask)) }}</span>
                  <span
                    v-else
                    class="text-muted-foreground"
                  >{{ t('lite.textdde1db57') }}</span>
                </div>
              </div>

              <div
                v-if="selectedTask.request_metadata?.poll_raw_response"
                class="space-y-2"
              >
                <div class="flex items-center justify-between">
                  <h4 class="text-xs font-medium text-muted-foreground uppercase tracking-wide flex items-center gap-2">
                    <FileJson class="w-3.5 h-3.5" /> {{ t('lite.text2213f4c3') }}
                  </h4>
                  <Button
                    variant="ghost"
                    size="sm"
                    class="h-5 px-1.5 text-xs"
                    @click="copyToClipboard(JSON.stringify(selectedTask.request_metadata.poll_raw_response, null, 2))"
                  >
                    <Copy class="w-3 h-3 mr-1" /> {{ t('lite.text4edd1d00') }}
                  </Button>
                </div>
                <div class="p-3 bg-muted/50 rounded-lg border border-border/40 overflow-x-auto max-h-48 overflow-y-auto">
                  <pre class="text-xs font-mono whitespace-pre-wrap break-all text-foreground/80">{{ formatJson(selectedTask.request_metadata.poll_raw_response) }}</pre>
                </div>
              </div>

              <div
                v-if="authStore.canOperateAdmin && isRunningStatus(selectedTask.status)"
                class="pt-4 border-t border-border/60"
              >
                <Button
                  variant="destructive"
                  class="w-full"
                  @click="cancelTask(selectedTask)"
                >
                  <XCircle class="w-4 h-4 mr-2" /> {{ t('lite.textd258a63c') }}
                </Button>
              </div>
            </div>
          </Card>
        </div>
      </Transition>
    </Teleport>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted, watch } from 'vue'
import { asyncTasksApi, type AsyncTaskItem, type AsyncTaskDetail, type AsyncTaskStatsResponse, type AsyncTaskStatus } from '@/api/async-tasks'
import { useToast } from '@/composables/useToast'
import { useClipboard } from '@/composables/useClipboard'
import { useI18n } from '@/i18n'
import {
  Card,
  Button,
  Input,
  Badge,
  Select,
  SelectTrigger,
  SelectValue,
  SelectContent,
  SelectItem,
  Table,
  TableHeader,
  TableBody,
  TableRow,
  TableHead,
  TableCell,
  Pagination,
} from '@/components/ui'
import ResponsiveTableLayout from '@/components/common/ResponsiveTableLayout.vue'
import {
  Zap,
  Loader2,
  FileJson,
  CheckCircle,
  Calendar,
  RefreshCw,
  User,
  Server,
  Clock,
  Timer,
  XCircle,
  X,
  AlertCircle,
  Eye,
  Copy,
} from 'lucide-vue-next'
import { useAuthStore } from '@/stores/auth'
import { log } from '@/utils/logger'

const STATUS_FILTER_OPTIONS = [
  { value: 'all', labelKey: 'lite.text1a4c26d9' },
  { value: 'queued', labelKey: 'lite.text4dcbbcfa' },
  { value: 'running', labelKey: 'lite.text59424970' },
  { value: 'retrying', labelKey: 'lite.textb7801301' },
  { value: 'succeeded', labelKey: 'lite.text51991a5d' },
  { value: 'failed', labelKey: 'lite.text3e3c8068' },
  { value: 'cancelled', labelKey: 'lite.texta5ffdc95' },
  { value: 'skipped', labelKey: 'lite.text9f38afd4' },
] as const

const ACTIVE_STATUSES = new Set(['running', 'retrying', 'processing', 'submitted', 'pending', 'queued'])
const STATUS_LABELS: Record<string, string> = {
  pending: '待处理',
  submitted: '已提交',
  queued: '排队中',
  running: '运行中',
  retrying: '重试中',
  processing: '处理中',
  succeeded: '成功',
  completed: '已完成',
  failed: '失败',
  cancelled: '已取消',
  skipped: '已跳过',
}

const authStore = useAuthStore()
const isAdmin = computed(() => authStore.canAccessAdmin)
const { toast } = useToast()
const { t } = useI18n()
const { copyToClipboard } = useClipboard()

const loading = ref(false)
const tasks = ref<AsyncTaskItem[]>([])
const stats = ref<AsyncTaskStatsResponse | null>(null)
const total = ref(0)
const currentPage = ref(1)
const pageSize = ref(20)
const filterStatus = ref('all')
const filterModel = ref('')
const showDetail = ref(false)
const selectedTask = ref<AsyncTaskDetail | null>(null)
const detailAutoRefresh = ref(false)
let detailRefreshInterval: ReturnType<typeof setInterval> | null = null
const isPageVisible = ref(typeof document === 'undefined' ? true : !document.hidden)
let overviewRefreshInFlight = false

const runningCount = computed(() =>
  stats.value?.running_count
  ?? stats.value?.processing_count
  ?? stats.value?.by_status?.running
  ?? stats.value?.by_status?.processing
  ?? 0
)

const statCards = computed(() => [
  { key: 'total', icon: Zap, iconBg: 'bg-primary/10', iconClass: 'text-primary', spin: false, value: stats.value?.total ?? '-', label: t('lite.text3be5a57c') },
  { key: 'running', icon: Loader2, iconBg: 'bg-blue-500/10', iconClass: 'text-blue-500', spin: runningCount.value > 0, value: runningCount.value || '-', label: t('lite.textfcb979ef') },
  { key: 'succeeded', icon: CheckCircle, iconBg: 'bg-green-500/10', iconClass: 'text-green-500', spin: false, value: stats.value?.by_status?.succeeded ?? '-', label: t('lite.texte99b48a2') },
  { key: 'registered', icon: Calendar, iconBg: 'bg-amber-500/10', iconClass: 'text-amber-500', spin: false, value: stats.value?.registered_tasks ?? '-', label: t('lite.text95e31fb7') },
])

const detailExecutionMetrics = computed(() => {
  const task = selectedTask.value
  if (!task) return []
  const items = [
    { label: t('lite.text65a48f78'), value: `${task.poll_count ?? task.attempt ?? 0} / ${task.max_poll_count ?? task.max_attempts ?? 1}` },
    { label: t('lite.texte2d53a6d'), value: `${task.retry_count ?? 0} / ${task.max_retries ?? task.max_attempts ?? 1}` },
    { label: t('lite.text461056f7'), value: task.poll_interval_seconds ? `${task.poll_interval_seconds}s` : (task.trigger ?? '-') },
  ]
  if (task.next_poll_at) {
    items.push({ label: t('lite.text04a11b62'), value: formatDate(task.next_poll_at) })
  }
  return items
})

const displayTaskName = (task: AsyncTaskItem | AsyncTaskDetail) => task.model || task.task_key || task.id
const displayTaskDescription = (task: AsyncTaskItem | AsyncTaskDetail) =>
  task.prompt || task.progress_message || task.error_message || (task.payload ? formatJson(task.payload) : task.trigger || task.kind || '-')
const displayTaskSource = (task: AsyncTaskItem | AsyncTaskDetail) =>
  task.provider_name ? `Provider: ${task.provider_name}` : (task.kind || task.trigger) ? `${task.kind ?? 'task'} / ${task.trigger ?? '-'}` : (task.owner_instance || '-')
const formatTaskAttempt = (task: AsyncTaskItem) =>
  task.duration_seconds ? `${task.duration_seconds}s` : `${task.attempt}/${task.max_attempts ?? 1}`
const finishTime = (task: AsyncTaskItem | AsyncTaskDetail) => task.finished_at || task.completed_at || null
const isRunningStatus = (status: string) => ACTIVE_STATUSES.has(status)

function showTaskError(title: string, error: unknown) {
  toast({ title, description: error instanceof Error ? error.message : String(error), variant: 'destructive' })
}

async function fetchTasks() {
  loading.value = true
  try {
    const response = await asyncTasksApi.list({
      status: filterStatus.value !== 'all' ? filterStatus.value as AsyncTaskStatus : undefined,
      task_key: filterModel.value || undefined,
      page: currentPage.value,
      page_size: pageSize.value,
    })
    tasks.value = response.items
    total.value = response.total
  } catch (error: unknown) {
    showTaskError('获取任务列表失败', error)
  } finally {
    loading.value = false
  }
}

async function fetchStats() {
  try {
    stats.value = await asyncTasksApi.getStats()
  } catch (error) {
    log.error('Failed to fetch stats', error)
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

async function openTaskDetail(task: AsyncTaskItem) {
  try {
    selectedTask.value = await asyncTasksApi.getDetail(task.id)
    showDetail.value = true
  } catch (error: unknown) {
    showTaskError('获取任务详情失败', error)
  }
}

async function refreshTaskDetail() {
  if (!selectedTask.value) return
  try {
    selectedTask.value = await asyncTasksApi.getDetail(selectedTask.value.id)
  } catch (error: unknown) {
    showTaskError('刷新失败', error)
  }
}

function toggleDetailAutoRefresh() {
  detailAutoRefresh.value = !detailAutoRefresh.value
  if (detailAutoRefresh.value) startDetailAutoRefresh()
  else stopDetailAutoRefresh()
}

function startDetailAutoRefresh() {
  if (!isPageVisible.value || detailRefreshInterval) return
  void refreshTaskDetail()
  detailRefreshInterval = setInterval(() => {
    if (isPageVisible.value && selectedTask.value && showDetail.value) void refreshTaskDetail()
  }, 5000)
}

function pauseDetailAutoRefresh() {
  if (detailRefreshInterval) {
    clearInterval(detailRefreshInterval)
    detailRefreshInterval = null
  }
}

function stopDetailAutoRefresh() {
  pauseDetailAutoRefresh()
  detailAutoRefresh.value = false
}

function closeDetail() {
  stopDetailAutoRefresh()
  showDetail.value = false
  selectedTask.value = null
}

async function cancelTask(task: AsyncTaskItem | AsyncTaskDetail) {
  if (!confirm(t('lite.text054940c9'))) return
  try {
    await asyncTasksApi.cancel(task.id)
    toast({ title: '任务已取消' })
    await refreshOverview()
    if (showDetail.value) closeDetail()
  } catch (error: unknown) {
    showTaskError('取消任务失败', error)
  }
}

function getStatusVariant(status: string): 'default' | 'secondary' | 'destructive' | 'outline' {
  if (status === 'succeeded' || status === 'completed') return 'default'
  if (status === 'failed') return 'destructive'
  return status === 'cancelled' ? 'outline' : 'secondary'
}

const getStatusLabel = (status: string) => STATUS_LABELS[status] || status

function formatDate(dateStr: string | null): string {
  if (!dateStr) return '-'
  return new Date(dateStr).toLocaleString('zh-CN', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
}

function formatDateFull(dateStr: string | null): string {
  if (!dateStr) return '-'
  return new Date(dateStr).toLocaleString('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit' })
}

function formatTimeWithMs(dateStr: string | null): string {
  if (!dateStr) return '-'
  const date = new Date(dateStr)
  const pad = (n: number, len = 2) => String(n).padStart(len, '0')
  return `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}.${pad(date.getMilliseconds(), 3)}`
}

function calcDuration(startStr: string, endStr: string): string {
  const diffMs = new Date(endStr).getTime() - new Date(startStr).getTime()
  if (diffMs < 1000) return `${diffMs}ms`
  const diffS = diffMs / 1000
  if (diffS < 60) return `${diffS.toFixed(1)}s`
  return `${Math.floor(diffS / 60)}m${Math.floor(diffS % 60)}s`
}

function formatJson(obj: unknown): string {
  try {
    return JSON.stringify(obj, null, 2)
  } catch {
    return String(obj)
  }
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

let filterTimeout: number
watch(filterStatus, () => {
  currentPage.value = 1
  void fetchTasks()
})
watch(filterModel, () => {
  clearTimeout(filterTimeout)
  filterTimeout = window.setTimeout(() => {
    currentPage.value = 1
    void fetchTasks()
  }, 400)
})

const hasProcessingTasks = computed(() => tasks.value.some(item => isRunningStatus(item.status)))

let autoRefreshInterval: ReturnType<typeof setInterval> | null = null
const AUTO_REFRESH_INTERVAL = 5000

function startAutoRefresh() {
  if (!isPageVisible.value || autoRefreshInterval) return
  autoRefreshInterval = setInterval(() => {
    if (isPageVisible.value && hasProcessingTasks.value && !loading.value) void refreshOverview()
  }, AUTO_REFRESH_INTERVAL)
}

function stopAutoRefresh() {
  if (autoRefreshInterval) {
    clearInterval(autoRefreshInterval)
    autoRefreshInterval = null
  }
}

watch(hasProcessingTasks, (has) => {
  if (has && isPageVisible.value) startAutoRefresh()
  else stopAutoRefresh()
}, { immediate: true })

function handleVisibilityChange() {
  isPageVisible.value = !document.hidden
  if (!isPageVisible.value) {
    stopAutoRefresh()
    pauseDetailAutoRefresh()
    return
  }
  if (hasProcessingTasks.value) startAutoRefresh()
  if (detailAutoRefresh.value && selectedTask.value && showDetail.value) startDetailAutoRefresh()
}

onMounted(() => {
  document.addEventListener('visibilitychange', handleVisibilityChange)
  void refreshOverview()
})

onUnmounted(() => {
  document.removeEventListener('visibilitychange', handleVisibilityChange)
  stopAutoRefresh()
  stopDetailAutoRefresh()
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

.time-arrow-container {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0 0.25rem;
}
.time-arrow {
  color: hsl(var(--muted-foreground));
}
.time-duration {
  position: absolute;
  top: -1rem;
  left: 50%;
  transform: translateX(-50%);
  font-size: 0.65rem;
  color: hsl(var(--muted-foreground));
  white-space: nowrap;
}
</style>

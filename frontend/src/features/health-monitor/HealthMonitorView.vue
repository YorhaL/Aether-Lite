<template>
  <div class="relative min-w-0 max-w-full space-y-5 pb-8">
    <header class="flex flex-wrap items-start justify-between gap-4 border-b border-border pb-5">
      <div>
        <h1 class="text-xl font-semibold">
          {{ publicPage ? t('ui.serviceStatus') : t('nav.healthMonitor') }}
        </h1>
        <p
          v-if="meta"
          class="mt-2 text-xs text-muted-foreground"
        >
          {{ t('ui.updatedAt7153f09') }} {{ dateTime(meta.generated_at) }}
          <span
            v-if="meta.freshness === 'stale'"
            class="ml-2 text-amber-600"
          >{{ t('ui.dataIsOutdated') }}</span>
          <span
            v-else-if="meta.freshness === 'unknown'"
            class="ml-2"
          >{{ t('ui.collectionProgressUnknown') }}</span>
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <div class="relative">
          <Search class="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
          <input
            v-model="searchInput"
            type="search"
            :placeholder="t('health.searchPlaceholder')"
            :aria-label="t('health.searchPlaceholder')"
            class="h-9 w-48 rounded-md border border-input bg-background pl-8 pr-7 text-sm sm:w-56"
            maxlength="128"
          >
          <button
            v-if="searchInput"
            type="button"
            :aria-label="t('ui.clearFilters')"
            class="absolute right-1.5 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded text-muted-foreground hover:bg-muted hover:text-foreground"
            @click="clearSearch"
          >
            <X class="h-3.5 w-3.5" />
          </button>
        </div>
        <label
          class="sr-only"
          for="health-window"
        >{{ t('ui.timeRange') }}</label>
        <select
          id="health-window"
          :value="window"
          class="h-9 rounded-md border border-input bg-background px-3 text-sm"
          @change="changeWindow"
        >
          <option value="1h">
            {{ t('ui.lastHourcf9f068') }}
          </option><option value="6h">
            {{ t('ui.last6Hours') }}
          </option><option value="24h">
            {{ t('ui.last24Hours7f4bb32') }}
          </option><option value="72h">
            {{ t('ui.last72Hours') }}
          </option>
        </select>
        <button
          v-if="showPublicationButton"
          type="button"
          class="flex h-9 items-center gap-2 rounded-md border border-input px-3 text-sm hover:bg-muted"
          @click="openPublication"
        >
          <Globe class="h-4 w-4" />{{ t('ui.statusPagePublishing') }}
        </button>
        <button
          type="button"
          :title="t('ui.refresh')"
          :aria-label="t('ui.refreshHealthData')"
          class="flex h-9 w-9 items-center justify-center rounded-md border border-input hover:bg-muted disabled:opacity-50"
          :disabled="loading"
          @click="load"
        >
          <RefreshCw
            class="h-4 w-4"
            :class="{ 'animate-spin': loading }"
          />
        </button>
      </div>
    </header>
    <nav
      class="flex gap-5 overflow-x-auto border-b border-border"
      :aria-label="t('ui.healthTargets')"
    >
      <button
        v-for="tab in tabs"
        :key="tab.kind"
        type="button"
        class="shrink-0 border-b-2 px-1 pb-3 text-sm"
        :class="kind === tab.kind ? 'border-primary font-medium text-foreground' : 'border-transparent text-muted-foreground'"
        :aria-current="kind === tab.kind ? 'page' : undefined"
        @click="selectTab(tab.kind)"
      >
        {{ tab.label }}
      </button>
    </nav>
    <div
      v-if="error"
      role="alert"
      class="flex items-start gap-2 border-l-2 border-destructive bg-destructive/5 px-4 py-3 text-sm text-destructive"
    >
      <AlertTriangle class="mt-0.5 h-4 w-4 shrink-0" />{{ error }}
    </div>
    <section
      v-if="summary"
      class="grid grid-cols-2 gap-y-5 border-b border-border pb-5 md:grid-cols-4"
      :aria-label="t('ui.healthSummary')"
    >
      <div>
        <div class="text-xs text-muted-foreground">
          {{ t('ui.overallStatus') }}
        </div><div class="mt-2 flex items-center gap-2 text-lg font-semibold">
          <span
            class="h-2.5 w-2.5 rounded-full"
            :class="statusColor(summary.status)"
          />{{ statusLabel(summary.status) }}
        </div><div class="mt-1 text-xs text-muted-foreground">
          {{ summary.object_count }} {{ t('ui.targets') }}
        </div>
      </div>
      <div>
        <div class="text-xs text-muted-foreground">
          {{ t('ui.serviceAvailability') }}
        </div><div class="mt-2 text-lg font-semibold tabular-nums">
          {{ percentage(summary.requests.service_availability.value) }}
        </div><div class="mt-1 text-xs text-muted-foreground">
          {{ summary.requests.service_availability.denominator.toLocaleString() }} {{ t('ui.validSamples') }}
        </div>
      </div>
      <div>
        <div class="text-xs text-muted-foreground">
          {{ t('ui.unhealthyTargets') }}
        </div><div class="mt-2 text-lg font-semibold tabular-nums">
          {{ summary.degraded_count + summary.unavailable_count }}
        </div><div class="mt-1 text-xs text-muted-foreground">
          {{ summary.unknown_count }} {{ t('ui.withUnknownStatus') }}
        </div>
      </div>
      <div>
        <div class="text-xs text-muted-foreground">
          {{ t('ui.finalRequestSuccessRate') }}
        </div><div class="mt-2 text-lg font-semibold tabular-nums">
          {{ percentage(summary.requests.request_success.value) }}
        </div><div class="mt-1 text-xs text-muted-foreground">
          {{ summary.requests.request_count.toLocaleString() }} {{ t('ui.requests') }}
        </div>
      </div>
    </section>
    <div
      v-if="loading && !page"
      role="status"
      class="flex min-h-48 items-center justify-center gap-2 text-sm text-muted-foreground"
    >
      <LoaderCircle class="h-4 w-4 animate-spin" />{{ t('ui.loading') }}
    </div>
    <template v-else-if="page">
      <div
        v-if="page.items.length === 0"
        class="border-y border-dashed border-border py-16 text-center text-sm text-muted-foreground"
      >
        {{ search ? t('health.noMatchingTargets') : publicPage ? t('ui.noPublicServicesInThisView') : t('ui.noMonitoredTargetsInThisView') }}
      </div>
      <div
        v-else
        class="relative max-w-full overflow-x-auto"
      >
        <table class="health-object-table w-full min-w-[820px] text-left text-sm">
          <thead class="border-b border-border text-xs text-muted-foreground">
            <tr>
              <th class="py-3 pr-4 font-medium">
                {{ activeLabel }}
              </th><th class="px-3 py-3 font-medium">
                {{ t('ui.status6320b4a') }}
              </th><th class="px-3 py-3 text-right font-medium">
                {{ t('ui.serviceAvailability') }}
              </th><th class="px-3 py-3 text-right font-medium">
                {{ t('stats.metric.requests') }}
              </th><th class="px-3 py-3 text-right font-medium">
                {{ t('ui.averageDuration') }}
              </th><th class="px-3 py-3 text-right font-medium">
                {{ t('health.averageTtfb') }}
              </th><th class="px-3 py-3 font-medium">
                {{ t('ui.windowStatus') }}
              </th><th class="w-10">
                <span class="sr-only">{{ t('ui.details') }}</span>
              </th>
            </tr>
          </thead>
          <tbody class="divide-y divide-border">
            <tr
              v-for="object in page.items"
              :key="object.id"
              class="hover:bg-muted/40"
            >
              <td class="max-w-64 py-4 pr-4">
                <button
                  class="break-words text-left font-medium hover:text-primary"
                  type="button"
                  @click="selectObject(object.id)"
                >
                  {{ object.name }}
                </button>
                <div
                  v-if="objectSubtitle(object)"
                  class="mt-0.5 truncate font-mono text-xs text-muted-foreground"
                >
                  {{ objectSubtitle(object) }}
                </div>
              </td>
              <td class="whitespace-nowrap px-3 py-4">
                <span class="inline-flex items-center gap-2"><span
                  class="h-2 w-2 rounded-full"
                  :class="statusColor(object.status)"
                />{{ statusLabel(object.status) }}</span><div
                  v-if="isLatestWindowHealthy(object)"
                  class="mt-1 text-xs text-emerald-600 dark:text-emerald-400"
                >
                  {{ t('health.latestWindowHealthy') }}
                </div><div
                  v-if="object.coverage.sample_status !== 'sufficient'"
                  class="mt-1 text-xs text-muted-foreground"
                >
                  {{ object.coverage.sample_status === 'empty' ? t('ui.noSample') : t('ui.insufficientSamples') }}
                </div><div
                  v-else-if="object.coverage.status === 'partial'"
                  class="mt-1 text-xs text-amber-600"
                >
                  {{ t('ui.incompleteClassification') }}
                </div>
              </td>
              <td class="px-3 py-4 text-right tabular-nums">
                {{ percentage(object.service_availability.value) }}
              </td><td class="px-3 py-4 text-right tabular-nums">
                {{ object.request_count.toLocaleString() }}
              </td><td class="whitespace-nowrap px-3 py-4 text-right tabular-nums">
                {{ durationMs(object.average_latency_ms) }}
              </td><td class="whitespace-nowrap px-3 py-4 text-right tabular-nums">
                {{ durationMs(object.average_first_byte_ms) }}
              </td>
              <td class="px-3 py-4">
                <div class="flex h-7 min-w-36 gap-0.5">
                  <span
                    v-for="(bucket, index) in object.timeline"
                    :key="index"
                    class="min-w-1 flex-1 rounded-sm"
                    :class="statusColor(bucket.status)"
                    :title="bucketTooltip(bucket)"
                  /><span
                    v-if="object.timeline.length === 0"
                    class="flex-1 rounded-sm bg-muted"
                    :title="t('ui.noSample')"
                  />
                </div>
              </td>
              <td class="pl-2">
                <button
                  type="button"
                  class="flex h-8 w-8 items-center justify-center rounded-md hover:bg-muted"
                  :aria-label="t('ui.viewValue', { name: object.name })"
                  :title="t('ui.viewDetails')"
                  @click="selectObject(object.id)"
                >
                  <ChevronRight class="h-4 w-4" />
                </button>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
      <div class="flex items-center justify-between gap-3 border-t border-border pt-4 text-xs text-muted-foreground">
        <span>{{ t('ui.total76e547a') }} {{ page.total }} {{ t('ui.targets') }}</span><div class="flex items-center gap-3">
          <button
            type="button"
            :title="t('userStats.pagination.previous')"
            :aria-label="t('userStats.pagination.previous')"
            class="flex h-8 w-8 items-center justify-center rounded-md border border-input disabled:opacity-30"
            :disabled="offset === 0 || loading"
            @click="setQuery({ offset: String(Math.max(0, offset - 25)) })"
          >
            <ChevronLeft class="h-4 w-4" />
          </button><span>{{ Math.floor(offset / 25) + 1 }} / {{ Math.max(1, Math.ceil(page.total / 25)) }}</span><button
            type="button"
            :title="t('userStats.pagination.next')"
            :aria-label="t('userStats.pagination.next')"
            class="flex h-8 w-8 items-center justify-center rounded-md border border-input disabled:opacity-30"
            :disabled="offset + 25 >= page.total || loading"
            @click="setQuery({ offset: String(offset + 25) })"
          >
            <ChevronRight class="h-4 w-4" />
          </button>
        </div>
      </div>
    </template>
    <Dialog
      :open="Boolean(selectedId)"
      :title="detail?.name || t('ui.healthDetails')"
      max-width="2xl"
      @update:open="closeDetail"
    >
      <div
        v-if="detailLoading"
        role="status"
        class="py-8 text-center text-sm text-muted-foreground"
      >
        {{ t('ui.loading') }}
      </div>
      <div
        v-else-if="detailError"
        role="alert"
        class="text-sm text-destructive"
      >
        {{ detailError }}
      </div>
      <div
        v-else-if="detail"
        class="space-y-5"
      >
        <div class="flex flex-wrap items-center gap-2 font-medium">
          <span
            class="h-2.5 w-2.5 rounded-full"
            :class="statusColor(detail.status)"
          />{{ statusLabel(detail.status) }}
          <span
            v-if="isLatestWindowHealthy(detail)"
            class="rounded-full bg-emerald-500/10 px-2 py-0.5 text-xs font-medium text-emerald-600 dark:text-emerald-400"
          >
            {{ t('health.latestWindowHealthy') }}
          </span>
        </div>
        <dl class="grid grid-cols-2 gap-x-6 gap-y-4 text-sm">
          <div>
            <dt class="text-muted-foreground">
              {{ t('ui.serviceAvailability') }}
            </dt><dd class="mt-1 font-medium tabular-nums">
              {{ percentage(detail.service_availability.value) }}
            </dd>
          </div><div>
            <dt class="text-muted-foreground">
              {{ t('ui.finalRequestSuccessRate') }}
            </dt><dd class="mt-1 font-medium tabular-nums">
              {{ percentage(detail.request_success.value) }}
            </dd>
          </div><div>
            <dt class="text-muted-foreground">
              {{ t('ui.averageDuration') }}
            </dt><dd class="mt-1 tabular-nums">
              {{ durationMs(detail.average_latency_ms) }}
            </dd>
          </div><div>
            <dt class="text-muted-foreground">
              {{ t('health.averageTtfb') }}
            </dt><dd class="mt-1 tabular-nums">
              {{ durationMs(detail.average_first_byte_ms) }}
            </dd>
          </div><div>
            <dt class="text-muted-foreground">
              {{ t('ui.validServiceSamples') }}
            </dt><dd class="mt-1 tabular-nums">
              {{ detail.service_availability.denominator.toLocaleString() }}
            </dd>
          </div><div>
            <dt class="text-muted-foreground">
              {{ t('ui.excludedRequests') }}
            </dt><dd class="mt-1 tabular-nums">
              {{ detail.coverage.excluded_count.toLocaleString() }}
            </dd>
          </div><div>
            <dt class="text-muted-foreground">
              {{ t('ui.unclassifiedFailures') }}
            </dt><dd class="mt-1 tabular-nums">
              {{ detail.coverage.unknown_failure_count.toLocaleString() }}
            </dd>
          </div><div>
            <dt class="text-muted-foreground">
              {{ t('ui.lastRequest') }}
            </dt><dd class="mt-1">
              {{ detail.last_request_at ? dateTime(detail.last_request_at) : t('ui.noTraffic') }}
            </dd>
          </div><template v-if="adminDetail">
            <div>
              <dt class="text-muted-foreground">
                {{ t('ui.channelAttemptSuccessRate') }}
              </dt><dd class="mt-1 tabular-nums">
                {{ percentage(adminDetail.attempts.success.value) }}
              </dd>
            </div><div>
              <dt class="text-muted-foreground">
                {{ t('ui.channelAttemptsInProgress') }}
              </dt><dd class="mt-1 tabular-nums">
                {{ adminDetail.attempts.in_progress_count }}
              </dd>
            </div>
          </template>
        </dl>
        <div class="flex h-10 gap-1">
          <span
            v-for="(bucket, index) in detail.timeline"
            :key="index"
            class="min-w-1 flex-1 rounded-sm"
            :class="statusColor(bucket.status)"
            :title="bucketTooltip(bucket)"
          /><span
            v-if="detail.timeline.length === 0"
            class="flex-1 rounded-sm bg-muted"
            :title="t('ui.noSample')"
          />
        </div>
        <RouterLink
          v-if="adminDetail"
          :to="usageLink"
          class="inline-flex items-center gap-2 text-sm font-medium text-primary"
        >
          {{ t('nav.usageRecords') }}<ArrowUpRight class="h-4 w-4" />
        </RouterLink>
      </div>
    </Dialog>
    <Dialog
      v-model:open="publicationOpen"
      :title="t('ui.statusPagePublishingStatus')"
      max-width="3xl"
    >
      <div
        v-if="publicationLoading"
        class="py-8 text-center text-sm text-muted-foreground"
      >
        {{ t('ui.loading') }}
      </div>
      <div
        v-else-if="publication"
        class="space-y-4"
      >
        <label class="flex items-center gap-2 text-sm font-medium"><input
          v-model="publication.enabled"
          type="checkbox"
          class="h-4 w-4 accent-primary"
        >{{ t('ui.enableTheStatusPage') }}</label>
        <div
          v-if="availablePublicationCandidates.length > 0"
          class="flex flex-wrap items-center gap-2 rounded-md border border-border/60 bg-muted/20 p-3"
        >
          <label
            for="health-publication-quick-add"
            class="text-xs font-medium text-muted-foreground"
          >{{ t('health.quickAddFromCatalog') }}</label>
          <select
            id="health-publication-quick-add"
            v-model="selectedCandidateKey"
            class="h-8 min-w-52 flex-1 rounded-md border border-input bg-background px-2 text-xs"
            @change="addSelectedCandidate"
          >
            <option value="">
              {{ t('health.selectTargetPlaceholder') }}
            </option>
            <option
              v-for="candidate in availablePublicationCandidates"
              :key="candidate.key"
              :value="candidate.key"
            >
              [{{ candidate.kind === 'api_format' ? t('ui.apiFormat') : t('ui.model') }}] {{ candidate.name }} ({{ candidate.value }})
            </option>
          </select>
        </div>
        <div class="overflow-x-auto">
          <table class="w-full min-w-[560px] text-left text-xs">
            <thead>
              <tr class="border-b border-border text-muted-foreground">
                <th class="pb-2 font-medium">
                  {{ t('ui.typeba40014') }}
                </th><th class="pb-2 font-medium">
                  {{ t('ui.monitoredTargets') }}
                </th><th class="pb-2 font-medium">
                  {{ t('ui.publicId') }}
                </th><th class="pb-2 font-medium">
                  {{ t('ui.publicName') }}
                </th><th />
              </tr>
            </thead><tbody>
              <tr
                v-for="(object, index) in publication.objects"
                :key="index"
              >
                <td class="py-2 pr-2">
                  <select
                    v-model="object.kind"
                    class="h-8 w-24 rounded-md border border-input bg-background px-2"
                  >
                    <option value="api_format">
                      {{ t('ui.apiFormat') }}
                    </option><option value="model">
                      {{ t('ui.model') }}
                    </option>
                  </select>
                </td><td class="pr-2">
                  <input
                    v-model="object.value"
                    :aria-label="t('ui.monitoredTargets')"
                    class="h-8 w-full rounded-md border border-input bg-background px-2"
                    maxlength="256"
                  >
                </td><td class="pr-2">
                  <input
                    v-model="object.public_id"
                    :aria-label="t('ui.publicId')"
                    class="h-8 w-full rounded-md border border-input bg-background px-2"
                    maxlength="80"
                  >
                </td><td class="pr-2">
                  <input
                    v-model="object.display_name"
                    :aria-label="t('ui.publicName')"
                    class="h-8 w-full rounded-md border border-input bg-background px-2"
                    maxlength="120"
                  >
                </td><td>
                  <button
                    type="button"
                    :title="t('ui.removePublicTarget')"
                    :aria-label="t('ui.removePublicTarget')"
                    class="flex h-8 w-8 items-center justify-center rounded-md hover:bg-muted"
                    @click="publication.objects.splice(index, 1)"
                  >
                    <Trash2 class="h-4 w-4" />
                  </button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <button
          type="button"
          class="inline-flex items-center gap-2 text-sm text-primary"
          @click="publication.objects.push({ public_id: '', kind: 'api_format', value: '', display_name: '' })"
        >
          <Plus class="h-4 w-4" />{{ t('ui.addTarget') }}
        </button>
        <div
          v-if="publicationError"
          role="alert"
          class="text-sm text-destructive"
        >
          {{ publicationError }}
        </div>
        <div class="flex justify-between border-t border-border pt-4">
          <RouterLink
            to="/status"
            target="_blank"
            class="inline-flex items-center gap-2 text-sm text-muted-foreground"
          >
            {{ t('ui.publicStatusPage') }}<ArrowUpRight class="h-4 w-4" />
          </RouterLink><button
            type="button"
            class="inline-flex h-9 items-center gap-2 rounded-md bg-primary px-4 text-sm text-primary-foreground disabled:opacity-50"
            :disabled="savingPublication"
            @click="savePublication"
          >
            <Save class="h-4 w-4" />{{ t('ui.save') }}
          </button>
        </div>
      </div>
      <div
        v-else-if="publicationError"
        role="alert"
        class="text-sm text-destructive"
      >
        {{ publicationError }}
      </div>
    </Dialog>
  </div>
</template>

<script setup lang="ts">
import { useI18n } from '@/i18n'
const props = withDefaults(defineProps<{
  isAdmin?: boolean
  canManagePublication?: boolean
  publicPage?: boolean
}>(), {
  isAdmin: false,
  canManagePublication: undefined,
  publicPage: false,
})

const { t, locale } = useI18n()

import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { AlertTriangle, ArrowUpRight, ChevronLeft, ChevronRight, Globe, LoaderCircle, Plus, RefreshCw, Save, Search, Trash2, X } from 'lucide-vue-next'
import Dialog from '@/components/ui/dialog/Dialog.vue'
import { browserTimezone } from '@/features/overview/query'
import {
  getAdminHealthObject, getAdminHealthObjects, getAdminHealthSummary, getHealthPublication,
  getPublicHealthObject, getPublicHealthObjects, getPublicHealthSummaryV2, saveHealthPublication,
  getUserHealthObject, getUserHealthObjects, getUserHealthSummary,
  type AdminHealthObject, type HealthMeta, type HealthObjectKind, type HealthObjectsPage,
  type HealthPublication, type HealthQuery, type HealthSummaryV2, type HealthWindow,
  type PublicHealthObject, type PublicHealthObjectKind, type PublicHealthQuery, type ServiceHealthStatus,
} from '@/api/endpoints/health-v2'

interface PublicationCandidate {
  key: string
  kind: PublicHealthObjectKind
  value: string
  name: string
}

const route = useRoute()
const router = useRouter()
const showPublicationButton = computed(() => props.isAdmin && (props.canManagePublication ?? true))
const tabs = computed(() => [
  { kind: 'api_format' as const, get label() { return t('ui.apiFormat') } },
  { kind: 'model' as const, get label() { return t('ui.model') } },
  ...(props.isAdmin ? [{ kind: 'provider' as const, get label() { return t('nav.providers') } }] : []),
])
const kind = computed<HealthObjectKind>(() => tabs.value.find(tab => tab.kind === route.query.kind)?.kind ?? 'api_format')
const window = computed<HealthWindow>(() => ['1h', '6h', '24h', '72h'].includes(String(route.query.window)) ? route.query.window as HealthWindow : '6h')
const offset = computed(() => { const value = Number(route.query.offset); return Number.isInteger(value) && value >= 0 && value <= 10_000 ? value : 0 })
const search = computed(() => typeof route.query.search === 'string' ? route.query.search.trim().slice(0, 128) : '')
const searchInput = ref(search.value)
const selectedId = computed(() => typeof route.query.object === 'string' ? route.query.object : '')
const activeLabel = computed(() => tabs.value.find(tab => tab.kind === kind.value)?.label)
const summary = ref<HealthSummaryV2 | null>(null)
const page = ref<HealthObjectsPage<PublicHealthObject | AdminHealthObject> | null>(null)
const meta = ref<HealthMeta | null>(null)
const loading = ref(false)
const error = ref('')
const detail = ref<PublicHealthObject | AdminHealthObject | null>(null)
const detailLoading = ref(false)
const detailError = ref('')
const adminDetail = computed(() => detail.value && 'attempts' in detail.value ? detail.value as AdminHealthObject : null)
let controller: AbortController | null = null
let detailController: AbortController | null = null
let loadVersion = 0
let detailVersion = 0
let refreshTimer: ReturnType<typeof setTimeout> | undefined
let searchTimer: ReturnType<typeof setTimeout> | undefined

const summaryQuery = computed<HealthQuery>(() => ({ kind: kind.value, window: window.value, limit: 25, offset: offset.value }))
const objectsQuery = computed<HealthQuery>(() => ({
  ...summaryQuery.value,
  ...(search.value ? { search: search.value } : {}),
}))

function setQuery(patch: Record<string, string | undefined>, push = false) {
  void router[push ? 'push' : 'replace']({ query: { ...route.query, ...patch } })
}
function selectTab(nextKind: HealthObjectKind) {
  clearTimeout(searchTimer)
  searchInput.value = ''
  setQuery({ kind: nextKind, offset: undefined, object: undefined, search: undefined }, true)
}
function changeWindow(event: Event) {
  setQuery({ window: (event.target as HTMLSelectElement).value, offset: undefined, object: undefined })
}
function clearSearch() {
  clearTimeout(searchTimer)
  searchInput.value = ''
  if (search.value) setQuery({ search: undefined, offset: undefined })
}
function selectObject(id: string) { setQuery({ object: id }, true) }
function closeDetail(open: boolean) { if (!open) setQuery({ object: undefined }) }
function percentage(value: number | null) { return value == null ? t('chart.unknown') : `${(value * 100).toFixed(2)}%` }
function durationMs(value: number | null | undefined) {
  if (value == null || !Number.isFinite(value)) return t('chart.unknown')
  if (Math.abs(value) < 1000) return `${Math.round(value).toLocaleString()} ms`
  return `${(value / 1000).toFixed(Math.abs(value) < 10_000 ? 2 : 1)} s`
}
function dateTime(value: string) {
  return new Date(value).toLocaleString(locale.value, { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
}
function statusLabel(status: ServiceHealthStatus) {
  return { healthy: t('health.status.healthy'), degraded: t('health.status.degraded'), unavailable: t('health.status.unavailable'), unknown: t('chart.unknown') }[status]
}
function statusColor(status: ServiceHealthStatus) {
  return { healthy: 'bg-emerald-500', degraded: 'bg-amber-500', unavailable: 'bg-red-500', unknown: 'bg-muted-foreground/25' }[status]
}
function isLatestWindowHealthy(object: PublicHealthObject | AdminHealthObject): boolean {
  if (object.status !== 'degraded' && object.status !== 'unavailable') return false
  for (let index = object.timeline.length - 1; index >= 0; index -= 1) {
    const bucket = object.timeline[index]
    if (bucket.status !== 'unknown') {
      return bucket.status === 'healthy'
    }
  }
  return false
}
function bucketTooltip(bucket: PublicHealthObject['timeline'][number]) {
  return t('ui.valueValueValueValueSamples', {
    value: dateTime(bucket.from),
    value2: dateTime(bucket.to),
    value3: statusLabel(bucket.status),
    value4: bucket.service_availability.denominator,
  })
}
function objectSubtitle(object: PublicHealthObject | AdminHealthObject): string | null {
  if (!props.isAdmin || kind.value === 'provider' || !('source_value' in object)) return null
  return object.source_value && object.source_value !== object.name ? object.source_value : null
}

async function load() {
  const version = ++loadVersion
  controller?.abort()
  clearTimeout(refreshTimer)
  controller = new AbortController()
  loading.value = true
  error.value = ''
  try {
    const [nextSummary, nextPage] = props.isAdmin
      ? await Promise.all([getAdminHealthSummary(summaryQuery.value, controller.signal), getAdminHealthObjects(objectsQuery.value, controller.signal)])
      : props.publicPage
        ? await Promise.all([getPublicHealthSummaryV2(summaryQuery.value as PublicHealthQuery, controller.signal), getPublicHealthObjects(objectsQuery.value as PublicHealthQuery, controller.signal)])
        : await Promise.all([getUserHealthSummary(summaryQuery.value as PublicHealthQuery, controller.signal), getUserHealthObjects(objectsQuery.value as PublicHealthQuery, controller.signal)])
    if (version !== loadVersion) return
    summary.value = nextSummary.data
    page.value = nextPage.data
    meta.value = nextSummary.meta
  } catch (cause) {
    if (version !== loadVersion || controller.signal.aborted) return
    const status = (cause as { response?: { status?: number } }).response?.status
    error.value = status === 404 && props.publicPage ? t('health.publicDisabled') : t('health.dataUnavailable')
  } finally {
    if (version === loadVersion) {
      loading.value = false
      refreshTimer = setTimeout(load, 60_000)
    }
  }
}

async function loadDetail() {
  const version = ++detailVersion
  detailController?.abort()
  detail.value = null
  detailError.value = ''
  if (!selectedId.value) { detailLoading.value = false; return }
  detailController = new AbortController()
  detailLoading.value = true
  try {
    const result = props.isAdmin
      ? await getAdminHealthObject(selectedId.value, summaryQuery.value, detailController.signal)
      : props.publicPage
        ? await getPublicHealthObject(selectedId.value, summaryQuery.value as PublicHealthQuery, detailController.signal)
        : await getUserHealthObject(selectedId.value, summaryQuery.value as PublicHealthQuery, detailController.signal)
    if (version === detailVersion) detail.value = result.data
  } catch {
    if (version === detailVersion && !detailController.signal.aborted) detailError.value = t('health.detailUnavailable')
  } finally {
    if (version === detailVersion) detailLoading.value = false
  }
}

function alignUtcSecond(value: string | undefined, roundUp: boolean): string | undefined {
  if (!value) return undefined
  const ms = Date.parse(value)
  if (!Number.isFinite(ms)) return undefined
  const aligned = (roundUp ? Math.ceil(ms / 1000) : Math.floor(ms / 1000)) * 1000
  return new Date(aligned).toISOString()
}

const usageLink = computed(() => ({
  path: '/admin/usage',
  query: {
    from: alignUtcSecond(meta.value?.range.from, false),
    to: alignUtcSecond(meta.value?.range.to, true),
    timezone: browserTimezone(),
    [kind.value === 'model' ? 'model' : kind.value === 'provider' ? 'provider_id' : 'api_format']: adminDetail.value?.source_value,
  },
}))

const publicationOpen = ref(false)
const publicationLoading = ref(false)
const publication = ref<HealthPublication | null>(null)
const publicationError = ref('')
const savingPublication = ref(false)
const publicationCandidates = ref<PublicationCandidate[]>([])
const selectedCandidateKey = ref('')

const availablePublicationCandidates = computed(() => {
  const existing = new Set(
    (publication.value?.objects ?? []).map(item => `${item.kind}:${item.value}`),
  )
  return publicationCandidates.value.filter(candidate => !existing.has(candidate.key))
})

function buildPublicIdSlug(value: string, usedIds: Set<string>): string {
  const base = value
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 72) || 'service'
  if (!usedIds.has(base)) return base
  for (let suffix = 2; suffix < 1000; suffix += 1) {
    const candidate = `${base.slice(0, 76)}-${suffix}`
    if (!usedIds.has(candidate)) return candidate
  }
  return `${base.slice(0, 70)}-${Date.now().toString(36)}`
}

function addSelectedCandidate() {
  if (!publication.value || !selectedCandidateKey.value) return
  const candidate = publicationCandidates.value.find(item => item.key === selectedCandidateKey.value)
  selectedCandidateKey.value = ''
  if (!candidate) return
  const usedIds = new Set(publication.value.objects.map(item => item.public_id))
  publication.value.objects.push({
    kind: candidate.kind,
    value: candidate.value,
    public_id: buildPublicIdSlug(candidate.value, usedIds),
    display_name: candidate.name.slice(0, 120),
  })
}

async function loadPublicationCandidates() {
  const [formatsResult, modelsResult] = await Promise.allSettled([
    getAdminHealthObjects({ kind: 'api_format', window: '24h', limit: 100, offset: 0 }),
    getAdminHealthObjects({ kind: 'model', window: '24h', limit: 100, offset: 0 }),
  ])
  const candidates: PublicationCandidate[] = []
  const seen = new Set<string>()
  const collect = (kindValue: PublicHealthObjectKind, result: PromiseSettledResult<Awaited<ReturnType<typeof getAdminHealthObjects>>>) => {
    if (result.status !== 'fulfilled') return
    for (const item of result.value.data.items) {
      if (typeof item.source_value !== 'string' || !item.source_value.trim()) continue
      const key = `${kindValue}:${item.source_value}`
      if (seen.has(key)) continue
      seen.add(key)
      candidates.push({ kind: kindValue, value: item.source_value, name: item.name || item.source_value, key })
    }
  }
  collect('api_format', formatsResult)
  collect('model', modelsResult)
  publicationCandidates.value = candidates
}

async function openPublication() {
  publicationOpen.value = true
  publicationLoading.value = true
  publication.value = null
  publicationError.value = ''
  selectedCandidateKey.value = ''
  try {
    const [config] = await Promise.all([getHealthPublication(), loadPublicationCandidates()])
    publication.value = config
  } catch {
    publicationError.value = t('health.publicationUnavailable')
  } finally {
    publicationLoading.value = false
  }
}

async function savePublication() {
  if (!publication.value) return
  savingPublication.value = true
  publicationError.value = ''
  try {
    publication.value = await saveHealthPublication(publication.value)
    publicationOpen.value = false
  } catch (cause) {
    publicationError.value = (cause as { response?: { data?: { detail?: string } } }).response?.data?.detail || t('health.saveFailed')
  } finally {
    savingPublication.value = false
  }
}

watch(search, next => {
  if (searchInput.value.trim() !== next) searchInput.value = next
})
watch(searchInput, next => {
  const trimmed = next.trim().slice(0, 128)
  if (trimmed === search.value) return
  clearTimeout(searchTimer)
  searchTimer = setTimeout(() => {
    setQuery({ search: trimmed || undefined, offset: undefined })
  }, 250)
})
watch([kind, window, offset, search, () => props.isAdmin, () => props.publicPage], () => {
  summary.value = null
  page.value = null
  void load()
}, { immediate: true })
watch([selectedId, kind, window], loadDetail, { immediate: true })
onBeforeUnmount(() => {
  ++loadVersion
  ++detailVersion
  controller?.abort()
  detailController?.abort()
  clearTimeout(refreshTimer)
  clearTimeout(searchTimer)
})
</script>

<style scoped>
.health-object-table th {
  white-space: nowrap;
}
.health-object-table td:first-child {
  min-width: 160px;
  overflow-wrap: anywhere;
}
</style>

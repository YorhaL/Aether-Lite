<template>
  <div class="relative min-w-0 max-w-full space-y-5 pb-8">
    <!-- Page Header -->
    <header class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
      <div class="min-w-0">
        <h1 class="text-xl font-semibold tracking-tight text-foreground">
          {{ publicPage ? t('ui.serviceStatus') : t('nav.healthMonitor') }}
        </h1>
        <p
          v-if="meta"
          class="mt-1 flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-xs text-muted-foreground"
        >
          <span>{{ t('health.meta.windowRange', { from: dateTime(meta.range.from), to: dateTime(meta.range.to) }) }}</span>
          <span aria-hidden="true">·</span>
          <span>{{ t('ui.updatedAt7153f09') }} {{ shortTime(meta.generated_at) }}</span>
          <span
            v-if="meta.freshness === 'stale'"
            class="text-amber-600 dark:text-amber-400"
          >{{ t('ui.dataIsOutdated') }}</span>
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <!-- Time Window Segmented Switcher -->
        <div
          role="group"
          :aria-label="t('ui.timeRange')"
          class="inline-flex h-9 items-center rounded-lg border border-border bg-muted/40 p-0.5 text-xs"
        >
          <button
            v-for="option in windowOptions"
            :key="option.value"
            type="button"
            class="h-full rounded-md px-2.5 font-medium transition-colors"
            :class="window === option.value
              ? 'bg-background text-foreground shadow-xs'
              : 'text-muted-foreground hover:text-foreground'"
            :aria-pressed="window === option.value"
            @click="selectWindow(option.value)"
          >
            {{ option.label }}
          </button>
        </div>
        <button
          v-if="showPublicationButton"
          type="button"
          class="inline-flex h-9 items-center gap-1.5 rounded-lg border border-border bg-background px-3 text-xs font-medium text-foreground transition-colors hover:bg-muted"
          @click="openPublication"
        >
          <Globe class="h-3.5 w-3.5" />{{ t('ui.statusPagePublishing') }}
        </button>
        <button
          type="button"
          :title="t('ui.refresh')"
          :aria-label="t('ui.refreshHealthData')"
          class="inline-flex h-9 w-9 items-center justify-center rounded-lg border border-border bg-background text-foreground transition-colors hover:bg-muted disabled:opacity-50"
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

    <!-- Error Alert -->
    <div
      v-if="error"
      role="alert"
      class="flex items-start gap-2.5 rounded-lg border border-destructive/30 bg-destructive/5 px-4 py-3 text-sm text-destructive"
    >
      <AlertTriangle class="mt-0.5 h-4 w-4 shrink-0" />
      <span>{{ error }}</span>
    </div>

    <!-- Hero Status Banner & KPI Cards -->
    <section
      v-if="summary"
      class="space-y-3.5"
      :aria-label="t('ui.healthSummary')"
    >
      <!-- Hero Banner -->
      <Card
        class="px-4 py-4 sm:px-5"
        :class="bannerCardClass(summary.status)"
      >
        <div class="flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
          <div class="flex min-w-0 items-start gap-3">
            <span class="relative mt-1 flex h-3 w-3 shrink-0">
              <span
                v-if="summary.status === 'healthy' || summary.status === 'unavailable'"
                class="absolute inline-flex h-full w-full animate-ping rounded-full opacity-40"
                :class="statusDotColor(summary.status)"
              />
              <span
                class="relative inline-flex h-3 w-3 rounded-full"
                :class="statusDotColor(summary.status)"
              />
            </span>
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <h2 class="text-base font-semibold tracking-tight text-foreground">
                  {{ bannerHeadline(summary.status) }}
                </h2>
                <Badge :variant="statusBadgeVariant(summary.status)">
                  {{ statusLabel(summary.status) }}
                </Badge>
              </div>
              <p class="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-muted-foreground">
                <span>
                  {{ t('health.banner.summaryBreakdown', {
                    healthy: summary.healthy_count,
                    degraded: summary.degraded_count,
                    unavailable: summary.unavailable_count,
                  }) }}
                </span>
                <template v-if="idleObjectCount > 0">
                  <span aria-hidden="true">·</span>
                  <span>{{ t('health.banner.idleNote', { count: idleObjectCount }) }}</span>
                </template>
                <span aria-hidden="true">·</span>
                <span>{{ summary.object_count }} {{ t('ui.targets') }}</span>
              </p>
            </div>
          </div>

          <!-- Overall 24-Bucket Heartbeat -->
          <div
            v-if="summaryTimeline.length > 0"
            class="w-full shrink-0 lg:w-64"
          >
            <div class="flex h-7 gap-0.5">
              <span
                v-for="(bucket, index) in summaryTimeline"
                :key="index"
                class="min-w-1 flex-1 rounded-xs transition-opacity hover:opacity-80"
                :class="statusBarColor(bucket.status)"
                :title="bucketTooltip(bucket)"
              />
            </div>
            <div class="mt-1 flex items-center justify-between text-[11px] tabular-nums text-muted-foreground">
              <span>{{ shortTime(summaryTimeline[0].from) }}</span>
              <span>{{ t('health.timeline.now') }}</span>
            </div>
          </div>
        </div>
      </Card>

      <!-- Cohesive Metric Cards (4 ops cards for Admin, 3 focused reliability cards for Users/Public) -->
      <div
        class="grid grid-cols-1 gap-3"
        :class="showVolumeMetrics ? 'sm:grid-cols-2 xl:grid-cols-4' : 'sm:grid-cols-3'"
      >
        <!-- 1. Window Availability -->
        <Card class="p-4">
          <div class="flex items-center justify-between gap-2 text-xs font-medium text-muted-foreground">
            <span>{{ isProviderAttemptSummary ? t('health.table.attemptAvailability') : t('health.kpi.windowAvailability') }}</span>
            <span class="rounded bg-muted px-1.5 py-0.5 text-[11px] font-normal">{{ window }}</span>
          </div>
          <div
            class="mt-2 text-2xl font-semibold tracking-tight tabular-nums"
            :class="availabilityTextColor(summary.requests.service_availability.value)"
          >
            {{ formatPercentage(summary.requests.service_availability.value) }}
          </div>
          <div class="mt-1 text-xs text-muted-foreground">
            <template v-if="showVolumeMetrics">
              <span>{{ (summary.requests.service_availability.denominator ?? 0).toLocaleString() }} {{ t('ui.validSamples') }}</span>
              <span
                v-if="(summary.requests.coverage.excluded_count ?? 0) > 0"
                class="block truncate text-[11px] text-muted-foreground/80"
              >
                {{ t('health.kpi.excludedNote', { count: (summary.requests.coverage.excluded_count ?? 0).toLocaleString() }) }}
              </span>
            </template>
            <span v-else>
              {{ t('health.kpi.availabilityReference', { window }) }}
            </span>
          </div>
        </Card>

        <!-- 2. Traffic Volume & End-to-End / Attempt Success (Admin only) -->
        <Card
          v-if="showVolumeMetrics"
          class="p-4"
        >
          <div class="text-xs font-medium text-muted-foreground">
            {{ isProviderAttemptSummary ? t('health.kpi.attemptVolume') : t('health.kpi.trafficVolume') }}
          </div>
          <div class="mt-2 text-2xl font-semibold tracking-tight tabular-nums text-foreground">
            {{ summaryTrafficVolume.toLocaleString() }}
          </div>
          <div class="mt-1 text-xs tabular-nums text-muted-foreground">
            <template v-if="isProviderAttemptSummary && summary.attempts">
              {{ t('health.kpi.attemptSuccess', { rate: formatPercentage(summary.attempts.success.value) }) }}
            </template>
            <template v-else>
              {{ t('health.kpi.endToEndSuccess', { rate: formatPercentage(summary.requests.request_success?.value) }) }}
            </template>
          </div>
        </Card>

        <!-- 3. Completed Request Latency (TTFB + Duration) -->
        <Card class="p-4">
          <div class="text-xs font-medium text-muted-foreground">
            {{ showVolumeMetrics ? t('health.kpi.responseLatency') : t('health.kpi.latencyReference') }}
          </div>
          <div class="mt-2 text-2xl font-semibold tracking-tight tabular-nums text-foreground">
            {{ durationMs(summary.requests.average_first_byte_ms) }}
          </div>
          <div class="mt-1 text-xs tabular-nums text-muted-foreground">
            {{ t('health.kpi.avgDurationSub', { duration: durationMs(summary.requests.average_latency_ms) }) }}
          </div>
        </Card>

        <!-- 4. Active / Healthy Monitored Targets -->
        <Card class="p-4">
          <div class="text-xs font-medium text-muted-foreground">
            {{ showVolumeMetrics ? t('health.kpi.activeTargets') : t('health.kpi.healthyServices') }}
          </div>
          <div class="mt-2 flex items-baseline gap-1.5 text-2xl font-semibold tracking-tight tabular-nums text-foreground">
            <span>{{ showVolumeMetrics ? activeObjectCount : summary.healthy_count }}</span>
            <span class="text-sm font-normal text-muted-foreground">/ {{ summary.object_count }}</span>
          </div>
          <div class="mt-1 text-xs">
            <span
              v-if="showVolumeMetrics && kind === 'provider' && (summary.open_circuit_provider_count ?? 0) > 0"
              class="font-medium text-destructive"
            >
              {{ t('health.kpi.openCircuits', { count: summary.open_circuit_provider_count ?? 0 }) }}
            </span>
            <span
              v-else
              class="text-muted-foreground"
            >
              {{ summary.degraded_count + summary.unavailable_count }} {{ t('ui.unhealthyTargets') }}
              <template v-if="idleObjectCount > 0"> · {{ idleObjectCount }} {{ t('health.status.idle') }}</template>
            </span>
          </div>
        </Card>
      </div>
    </section>

    <!-- Main Monitoring Table Card -->
    <Card class="overflow-hidden">
      <!-- Card Toolbar: Dimension Tabs + Filter Pills + Search -->
      <div class="flex flex-col gap-3 border-b border-border/60 px-4 py-3 sm:px-5 lg:flex-row lg:items-center lg:justify-between">
        <nav
          class="flex items-center gap-1 overflow-x-auto"
          :aria-label="t('ui.healthTargets')"
        >
          <button
            v-for="tab in tabs"
            :key="tab.kind"
            type="button"
            class="shrink-0 rounded-lg px-3 py-1.5 text-sm font-medium transition-colors"
            :class="kind === tab.kind
              ? 'bg-primary/10 text-primary'
              : 'text-muted-foreground hover:bg-muted hover:text-foreground'"
            :aria-current="kind === tab.kind ? 'page' : undefined"
            @click="selectTab(tab.kind)"
          >
            {{ tab.label }}
          </button>
        </nav>

        <div class="flex flex-wrap items-center gap-2">
          <!-- Activity / Issue Filter Pills -->
          <div
            role="group"
            class="inline-flex h-8 items-center rounded-lg border border-border bg-muted/40 p-0.5 text-xs"
          >
            <button
              v-for="option in filterOptions"
              :key="option.value"
              type="button"
              class="h-full rounded-md px-2.5 font-medium transition-colors"
              :class="filter === option.value
                ? 'bg-background text-foreground shadow-xs'
                : 'text-muted-foreground hover:text-foreground'"
              :aria-pressed="filter === option.value"
              @click="selectFilter(option.value)"
            >
              {{ option.label }}
            </button>
          </div>

          <!-- Scoped Search -->
          <div class="relative min-w-0 flex-1 sm:flex-initial">
            <Search class="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground" />
            <input
              v-model="searchInput"
              type="search"
              :placeholder="t('health.searchPlaceholder')"
              :aria-label="t('health.searchPlaceholder')"
              class="h-8 w-full rounded-lg border border-input bg-background pl-8 pr-7 text-xs text-foreground placeholder:text-muted-foreground focus:outline-none focus:ring-2 focus:ring-ring/40 sm:w-52"
              maxlength="128"
            >
            <button
              v-if="searchInput"
              type="button"
              :aria-label="t('ui.clearFilters')"
              class="absolute right-1 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded text-muted-foreground hover:bg-muted hover:text-foreground"
              @click="clearSearch"
            >
              <X class="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      </div>

      <!-- Initial Loading State -->
      <div
        v-if="loading && !page"
        role="status"
        class="flex min-h-52 items-center justify-center gap-2 text-sm text-muted-foreground"
      >
        <LoaderCircle class="h-4 w-4 animate-spin" />{{ t('ui.loading') }}
      </div>

      <template v-else-if="page">
        <!-- Empty State -->
        <div
          v-if="page.items.length === 0"
          class="px-6 py-16 text-center text-sm text-muted-foreground"
        >
          {{ (search || filter !== 'all') ? t('health.noMatchingTargets') : publicPage ? t('ui.noPublicServicesInThisView') : t('ui.noMonitoredTargetsInThisView') }}
        </div>

        <!-- Data Table -->
        <div
          v-else
          class="relative max-w-full overflow-x-auto transition-opacity"
          :class="{ 'opacity-65': loading }"
        >
          <table
            class="health-object-table w-full text-left text-sm"
            :class="showVolumeMetrics ? 'min-w-[820px]' : 'min-w-[700px]'"
          >
            <thead class="border-b border-border/60 bg-muted/25 text-xs text-muted-foreground">
              <tr>
                <th class="py-3 pl-4 pr-4 font-medium sm:pl-5">
                  {{ activeLabel }}
                </th>
                <th class="px-3 py-3 font-medium">
                  {{ t('health.table.currentStatus') }}
                </th>
                <th class="px-3 py-3 text-right font-medium">
                  {{ kind === 'provider' ? t('health.table.attemptAvailability') : t('health.table.availability') }}
                </th>
                <th
                  v-if="showVolumeMetrics"
                  class="px-3 py-3 text-right font-medium"
                >
                  {{ kind === 'provider' ? t('health.table.attempts') : t('stats.metric.requests') }}
                </th>
                <th class="px-3 py-3 text-right font-medium">
                  {{ t('health.averageTtfb') }}
                </th>
                <th class="px-3 py-3 text-right font-medium">
                  {{ t('ui.averageDuration') }}
                </th>
                <th class="px-3 py-3 font-medium">
                  {{ t('health.table.timeline') }}
                </th>
                <th class="w-10 pr-3">
                  <span class="sr-only">{{ t('ui.details') }}</span>
                </th>
              </tr>
            </thead>
            <tbody class="divide-y divide-border/60">
              <tr
                v-for="object in page.items"
                :key="object.id"
                class="cursor-pointer transition-colors hover:bg-muted/35"
                @click="selectObject(object.id)"
              >
                <!-- Object Name -->
                <td class="max-w-64 py-3.5 pl-4 pr-4 sm:pl-5">
                  <button
                    class="break-words text-left font-medium text-foreground hover:text-primary"
                    type="button"
                    @click.stop="selectObject(object.id)"
                  >
                    {{ object.name }}
                  </button>
                  <div
                    v-if="objectSubtitle(object)"
                    class="mt-0.5 truncate font-mono text-[11px] text-muted-foreground"
                  >
                    {{ objectSubtitle(object) }}
                  </div>
                </td>

                <!-- Current Status + Live Annotations -->
                <td class="whitespace-nowrap px-3 py-3.5">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <Badge :variant="statusBadgeVariant(object.status)">
                      <span
                        class="mr-1.5 h-1.5 w-1.5 rounded-full"
                        :class="statusDotColor(object.status)"
                      />
                      {{ objectStatusLabel(object) }}
                    </Badge>
                    <Badge
                      v-if="openCircuitSummary(object)"
                      variant="destructive"
                      class="text-[11px]"
                    >
                      {{ openCircuitSummary(object) }}
                    </Badge>
                  </div>
                  <div
                    v-if="windowDivergenceHint(object)"
                    class="mt-1 text-[11px]"
                    :class="windowDivergenceHint(object)!.className"
                  >
                    {{ windowDivergenceHint(object)!.text }}
                  </div>
                  <div
                    v-else-if="showVolumeMetrics && object.coverage.status === 'partial'"
                    class="mt-1 text-[11px] text-amber-600 dark:text-amber-400"
                  >
                    {{ t('ui.incompleteClassification') }}
                  </div>
                </td>

                <!-- Window Availability (+ Recent Delta when meaningfully different) -->
                <td class="whitespace-nowrap px-3 py-3.5 text-right tabular-nums">
                  <div
                    class="font-medium"
                    :class="availabilityTextColor(object.service_availability.value)"
                  >
                    {{ formatPercentage(object.service_availability.value) }}
                  </div>
                  <div
                    v-if="recentAvailabilitySubtext(object)"
                    class="mt-0.5 text-[11px] text-muted-foreground"
                  >
                    {{ recentAvailabilitySubtext(object) }}
                  </div>
                </td>

                <!-- Request / Attempt Volume (+ Failure Count, Admin only) -->
                <td
                  v-if="showVolumeMetrics"
                  class="whitespace-nowrap px-3 py-3.5 text-right tabular-nums"
                >
                  <div class="text-foreground">
                    {{ objectVolume(object).toLocaleString() }}
                  </div>
                  <div
                    v-if="objectFailedCount(object) > 0"
                    class="mt-0.5 text-[11px] text-destructive"
                  >
                    {{ t('health.table.failedCount', { count: objectFailedCount(object).toLocaleString() }) }}
                  </div>
                  <div
                    v-else-if="objectInProgressCount(object) > 0"
                    class="mt-0.5 text-[11px] text-muted-foreground"
                  >
                    {{ t('health.table.inProgressCount', { count: objectInProgressCount(object).toLocaleString() }) }}
                  </div>
                </td>

                <!-- Completed TTFB (chronologically before total duration) -->
                <td class="whitespace-nowrap px-3 py-3.5 text-right tabular-nums text-foreground">
                  {{ durationMs(object.average_first_byte_ms) }}
                </td>

                <!-- Completed Total Duration -->
                <td class="whitespace-nowrap px-3 py-3.5 text-right tabular-nums text-muted-foreground">
                  {{ durationMs(object.average_latency_ms) }}
                </td>

                <!-- 24-Bucket Window Trend -->
                <td class="px-3 py-3.5">
                  <div class="flex h-7 min-w-40 gap-0.5">
                    <span
                      v-for="(bucket, index) in object.timeline"
                      :key="index"
                      class="min-w-1 flex-1 rounded-xs transition-transform hover:scale-y-110"
                      :class="statusBarColor(bucket.status)"
                      :title="bucketTooltip(bucket)"
                    />
                    <span
                      v-if="object.timeline.length === 0"
                      class="flex-1 rounded-xs bg-muted"
                      :title="t('ui.noSample')"
                    />
                  </div>
                </td>

                <!-- Detail Action -->
                <td class="pr-3">
                  <button
                    type="button"
                    class="flex h-8 w-8 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
                    :aria-label="t('ui.viewValue', { name: object.name })"
                    :title="t('ui.viewDetails')"
                    @click.stop="selectObject(object.id)"
                  >
                    <ChevronRight class="h-4 w-4" />
                  </button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>

        <!-- Card Footer: Legend + Pagination -->
        <div class="flex flex-wrap items-center justify-between gap-3 border-t border-border/60 bg-muted/15 px-4 py-3 text-xs text-muted-foreground sm:px-5">
          <div class="flex flex-wrap items-center gap-x-4 gap-y-1">
            <span class="inline-flex items-center gap-1.5">
              <span class="h-2 w-2 rounded-xs bg-emerald-500" />{{ t('health.legend.healthy') }}
            </span>
            <span class="inline-flex items-center gap-1.5">
              <span class="h-2 w-2 rounded-xs bg-amber-500" />{{ t('health.legend.degraded') }}
            </span>
            <span class="inline-flex items-center gap-1.5">
              <span class="h-2 w-2 rounded-xs bg-red-500" />{{ t('health.legend.unavailable') }}
            </span>
            <span class="inline-flex items-center gap-1.5">
              <span class="h-2 w-2 rounded-xs bg-muted-foreground/25" />{{ t('health.legend.idle') }}
            </span>
          </div>
          <div class="flex items-center gap-3">
            <span>{{ t('ui.total76e547a') }} {{ page.total }} {{ t('ui.targets') }}</span>
            <div class="flex items-center gap-1.5">
              <button
                type="button"
                :title="t('userStats.pagination.previous')"
                :aria-label="t('userStats.pagination.previous')"
                class="flex h-7 w-7 items-center justify-center rounded-md border border-border bg-background text-foreground transition-colors hover:bg-muted disabled:opacity-35"
                :disabled="offset === 0 || loading"
                @click="setQuery({ offset: String(Math.max(0, offset - 25)) })"
              >
                <ChevronLeft class="h-4 w-4" />
              </button>
              <span class="min-w-10 text-center tabular-nums">
                {{ Math.floor(offset / 25) + 1 }} / {{ Math.max(1, Math.ceil(page.total / 25)) }}
              </span>
              <button
                type="button"
                :title="t('userStats.pagination.next')"
                :aria-label="t('userStats.pagination.next')"
                class="flex h-7 w-7 items-center justify-center rounded-md border border-border bg-background text-foreground transition-colors hover:bg-muted disabled:opacity-35"
                :disabled="offset + 25 >= page.total || loading"
                @click="setQuery({ offset: String(offset + 25) })"
              >
                <ChevronRight class="h-4 w-4" />
              </button>
            </div>
          </div>
        </div>
      </template>
    </Card>

    <!-- Target Detail Dialog -->
    <Dialog
      :open="Boolean(selectedId)"
      :title="detail?.name || t('ui.healthDetails')"
      max-width="2xl"
      @update:open="closeDetail"
    >
      <div
        v-if="detailLoading && !detail"
        role="status"
        class="py-10 text-center text-sm text-muted-foreground"
      >
        {{ t('ui.loading') }}
      </div>
      <div
        v-else-if="detailError && !detail"
        role="alert"
        class="rounded-lg border border-destructive/30 bg-destructive/5 px-4 py-3 text-sm text-destructive"
      >
        {{ detailError }}
      </div>
      <div
        v-else-if="detail"
        class="space-y-4"
      >
        <!-- Status Strip -->
        <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border/70 bg-muted/25 px-3.5 py-2.5">
          <div class="flex flex-wrap items-center gap-2">
            <Badge :variant="statusBadgeVariant(detail.status)">
              <span
                class="mr-1.5 h-1.5 w-1.5 rounded-full"
                :class="statusDotColor(detail.status)"
              />
              {{ objectStatusLabel(detail) }}
            </Badge>
            <Badge
              v-if="detail.window_status && detail.window_status !== detail.status"
              :variant="statusBadgeVariant(detail.window_status)"
            >
              {{ t('health.detail.windowStatus') }}: {{ statusLabel(detail.window_status) }}
            </Badge>
            <Badge
              v-else-if="!detail.window_status && isLatestWindowHealthy(detail)"
              variant="success"
            >
              {{ t('health.latestWindowHealthy') }}
            </Badge>
            <Badge
              v-if="openCircuitSummary(detail)"
              variant="destructive"
            >
              {{ openCircuitSummary(detail) }}
            </Badge>
          </div>
          <span
            v-if="showVolumeMetrics"
            class="text-xs text-muted-foreground"
          >
            {{ t('ui.lastRequest') }}: {{ detail.last_request_at ? dateTime(detail.last_request_at) : t('ui.noTraffic') }}
          </span>
          <span
            v-else
            class="text-xs text-muted-foreground"
          >
            {{ t('ui.timeRange') }}: {{ window }}
          </span>
        </div>

        <!-- Interactive 24-Bucket Timeline -->
        <div class="rounded-lg border border-border/70 p-3.5">
          <div class="mb-2 flex items-center justify-between text-xs text-muted-foreground">
            <span class="font-medium text-foreground">{{ t('health.table.timeline') }} ({{ window }})</span>
            <span
              v-if="detail.timeline.length > 0"
              class="tabular-nums"
            >
              {{ dateTime(detail.timeline[0].from) }} – {{ t('health.timeline.now') }}
            </span>
          </div>
          <div
            class="flex h-11 gap-1"
            @mouseleave="inspectedBucketIndex = null"
          >
            <button
              v-for="(bucket, index) in detail.timeline"
              :key="index"
              type="button"
              class="min-w-1 flex-1 rounded-xs transition-all"
              :class="[
                statusBarColor(bucket.status),
                inspectedBucketIndex === index ? 'ring-2 ring-foreground/60 ring-offset-1 ring-offset-background' : 'hover:opacity-85',
              ]"
              :title="bucketTooltip(bucket)"
              @mouseenter="inspectedBucketIndex = index"
              @focus="inspectedBucketIndex = index"
              @click="inspectedBucketIndex = index"
            />
            <span
              v-if="detail.timeline.length === 0"
              class="flex-1 rounded-xs bg-muted"
              :title="t('ui.noSample')"
            />
          </div>
          <div class="mt-2.5 flex min-h-5 items-center justify-between gap-2 text-xs tabular-nums text-muted-foreground">
            <span
              v-if="inspectedBucket"
              class="font-medium text-foreground"
            >
              {{ bucketTooltip(inspectedBucket) }}
            </span>
            <span v-else>{{ t('health.timeline.hoverHint') }}</span>
          </div>
        </div>

        <!-- Grouped Metric Cards -->
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <!-- Group 1: Availability & Sampling (Admin) / Reliability Overview (User & Public) -->
          <div class="rounded-lg border border-border/70 p-3.5">
            <h3 class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
              {{ showVolumeMetrics ? t('health.detail.sectionAvailability') : t('health.detail.sectionStability') }}
            </h3>
            <dl class="mt-3 space-y-2.5 text-sm">
              <div class="flex items-baseline justify-between gap-3">
                <dt class="text-muted-foreground">
                  {{ detail.metric_basis === 'attempts' ? t('health.table.attemptAvailability') : t('ui.serviceAvailability') }}
                </dt>
                <dd class="text-right font-semibold tabular-nums">
                  {{ formatPercentage(detail.service_availability.value) }}
                  <span
                    v-if="showVolumeMetrics && detail.service_availability.numerator != null && detail.service_availability.denominator != null"
                    class="ml-1 text-xs font-normal text-muted-foreground"
                  >
                    ({{ detail.service_availability.numerator.toLocaleString() }}/{{ detail.service_availability.denominator.toLocaleString() }})
                  </span>
                </dd>
              </div>
              <div
                v-if="detail.recent_availability && detail.recent_availability.value != null"
                class="flex items-baseline justify-between gap-3"
              >
                <dt class="text-muted-foreground">
                  {{ t('health.detail.recentAvailability') }}
                </dt>
                <dd class="text-right font-medium tabular-nums">
                  {{ formatPercentage(detail.recent_availability.value) }}
                  <span
                    v-if="showVolumeMetrics && detail.recent_availability.numerator != null && detail.recent_availability.denominator != null"
                    class="ml-1 text-xs font-normal text-muted-foreground"
                  >
                    ({{ detail.recent_availability.numerator.toLocaleString() }}/{{ detail.recent_availability.denominator.toLocaleString() }})
                  </span>
                </dd>
              </div>
              <template v-if="showVolumeMetrics">
                <div class="flex items-baseline justify-between gap-3">
                  <dt class="text-muted-foreground">
                    {{ t('ui.finalRequestSuccessRate') }}
                  </dt>
                  <dd class="text-right tabular-nums">
                    {{ formatPercentage(detail.request_success?.value) }}
                  </dd>
                </div>
                <div class="flex items-start justify-between gap-3 border-t border-border/50 pt-2">
                  <dt class="text-muted-foreground">
                    <div>{{ t('ui.excludedRequests') }}</div>
                    <div class="text-[11px] text-muted-foreground/75">
                      {{ t('health.detail.excludedHint') }}
                    </div>
                  </dt>
                  <dd class="shrink-0 tabular-nums">
                    {{ (detail.coverage.excluded_count ?? 0).toLocaleString() }}
                  </dd>
                </div>
                <div class="flex items-baseline justify-between gap-3">
                  <dt class="text-muted-foreground">
                    {{ t('ui.unclassifiedFailures') }}
                  </dt>
                  <dd
                    class="tabular-nums"
                    :class="(detail.coverage.unknown_failure_count ?? 0) > 0 ? 'font-medium text-amber-600 dark:text-amber-400' : ''"
                  >
                    {{ (detail.coverage.unknown_failure_count ?? 0).toLocaleString() }}
                  </dd>
                </div>
              </template>
              <div
                v-else-if="detail.window_status"
                class="flex items-baseline justify-between gap-3 border-t border-border/50 pt-2"
              >
                <dt class="text-muted-foreground">
                  {{ t('health.detail.windowStatus') }}
                </dt>
                <dd class="font-medium">
                  {{ statusLabel(detail.window_status) }}
                </dd>
              </div>
            </dl>
          </div>

          <!-- Group 2: Completed Latency Performance -->
          <div class="rounded-lg border border-border/70 p-3.5">
            <h3 class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
              {{ showVolumeMetrics ? t('health.detail.sectionLatency') : t('health.detail.sectionLatencyUser') }}
            </h3>
            <dl class="mt-3 space-y-3 text-sm">
              <div class="flex items-baseline justify-between gap-3">
                <dt class="text-muted-foreground">
                  {{ t('health.averageTtfb') }}
                </dt>
                <dd class="text-right">
                  <div class="font-semibold tabular-nums">
                    {{ durationMs(detail.average_first_byte_ms) }}
                  </div>
                  <div
                    v-if="showVolumeMetrics && (detail.first_byte_sample_count ?? 0) > 0"
                    class="text-[11px] tabular-nums text-muted-foreground"
                  >
                    {{ t('health.detail.completedSamples', { count: (detail.first_byte_sample_count ?? 0).toLocaleString() }) }}
                  </div>
                </dd>
              </div>
              <div class="flex items-baseline justify-between gap-3">
                <dt class="text-muted-foreground">
                  {{ t('ui.averageDuration') }}
                </dt>
                <dd class="text-right">
                  <div class="font-semibold tabular-nums">
                    {{ durationMs(detail.average_latency_ms) }}
                  </div>
                  <div
                    v-if="showVolumeMetrics && (detail.latency_sample_count ?? 0) > 0"
                    class="text-[11px] tabular-nums text-muted-foreground"
                  >
                    {{ t('health.detail.completedSamples', { count: (detail.latency_sample_count ?? 0).toLocaleString() }) }}
                  </div>
                </dd>
              </div>
              <div
                v-if="showVolumeMetrics"
                class="flex items-baseline justify-between gap-3 border-t border-border/50 pt-2"
              >
                <dt class="text-muted-foreground">
                  {{ t('ui.validServiceSamples') }}
                </dt>
                <dd class="tabular-nums">
                  {{ (detail.service_availability.denominator ?? 0).toLocaleString() }}
                </dd>
              </div>
            </dl>
          </div>
        </div>

        <!-- Group 3: Admin Upstream & Circuit Breaker Diagnostics -->
        <div
          v-if="adminDetail"
          class="rounded-lg border border-border/70 p-3.5"
        >
          <h3 class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
            {{ t('health.detail.sectionUpstream') }}
          </h3>
          <dl class="mt-3 grid grid-cols-1 gap-x-6 gap-y-2.5 text-sm sm:grid-cols-2">
            <div class="flex items-baseline justify-between gap-3">
              <dt class="text-muted-foreground">
                {{ t('ui.channelAttemptSuccessRate') }}
              </dt>
              <dd class="font-medium tabular-nums">
                {{ formatPercentage(adminDetail.attempts.success.value) }}
                <span
                  v-if="(adminDetail.attempts.success.denominator ?? 0) > 0"
                  class="ml-1 text-xs font-normal text-muted-foreground"
                >
                  ({{ adminDetail.attempts.succeeded_count.toLocaleString() }}/{{ (adminDetail.attempts.success.denominator ?? 0).toLocaleString() }})
                </span>
              </dd>
            </div>
            <div class="flex items-baseline justify-between gap-3">
              <dt class="text-muted-foreground">
                {{ t('ui.channelAttemptsInProgress') }}
              </dt>
              <dd class="tabular-nums">
                {{ adminDetail.attempts.in_progress_count.toLocaleString() }}
              </dd>
            </div>
            <div
              v-if="adminDetail.circuit_breaker"
              class="flex items-start justify-between gap-3 sm:col-span-2 sm:border-t sm:border-border/50 sm:pt-2.5"
            >
              <dt class="text-muted-foreground">
                {{ t('health.detail.circuitBreaker') }}
              </dt>
              <dd class="text-right">
                <div
                  class="font-medium"
                  :class="adminDetail.circuit_breaker.open_keys > 0 ? 'text-destructive' : 'text-emerald-600 dark:text-emerald-400'"
                >
                  <template v-if="adminDetail.circuit_breaker.open_keys > 0">
                    {{ t('health.table.circuitOpen', { open: adminDetail.circuit_breaker.open_keys, total: adminDetail.circuit_breaker.active_keys }) }}
                  </template>
                  <template v-else-if="adminDetail.circuit_breaker.active_keys > 0">
                    {{ t('health.table.circuitHealthy', { total: adminDetail.circuit_breaker.active_keys }) }}
                  </template>
                  <template v-else>
                    {{ t('health.table.noCircuitKeys') }}
                  </template>
                </div>
                <div
                  v-if="adminDetail.circuit_breaker.open_formats.length > 0"
                  class="mt-0.5 font-mono text-xs text-muted-foreground"
                >
                  {{ t('health.detail.openFormats', { formats: adminDetail.circuit_breaker.open_formats.join(', ') }) }}
                </div>
              </dd>
            </div>
          </dl>
        </div>

        <!-- Detail Footer Action -->
        <div
          v-if="adminDetail"
          class="flex items-center justify-end border-t border-border/60 pt-3"
        >
          <RouterLink
            :to="usageLink"
            class="inline-flex h-9 items-center gap-1.5 rounded-lg border border-border bg-background px-3.5 text-sm font-medium text-primary transition-colors hover:bg-muted"
          >
            {{ t('health.detail.inspectUsage') }}
            <ArrowUpRight class="h-4 w-4" />
          </RouterLink>
        </div>
      </div>
    </Dialog>

    <!-- Publication Editor Dialog -->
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
        <label class="flex items-center gap-2 text-sm font-medium">
          <input
            v-model="publication.enabled"
            type="checkbox"
            class="h-4 w-4 accent-primary"
          >
          {{ t('ui.enableTheStatusPage') }}
        </label>
        <div
          v-if="availablePublicationCandidates.length > 0"
          class="flex flex-wrap items-center gap-2 rounded-lg border border-border/60 bg-muted/20 p-3"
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
                </th>
                <th class="pb-2 font-medium">
                  {{ t('ui.monitoredTargets') }}
                </th>
                <th class="pb-2 font-medium">
                  {{ t('ui.publicId') }}
                </th>
                <th class="pb-2 font-medium">
                  {{ t('ui.publicName') }}
                </th>
                <th />
              </tr>
            </thead>
            <tbody>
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
                    </option>
                    <option value="model">
                      {{ t('ui.model') }}
                    </option>
                  </select>
                </td>
                <td class="pr-2">
                  <input
                    v-model="object.value"
                    :aria-label="t('ui.monitoredTargets')"
                    class="h-8 w-full rounded-md border border-input bg-background px-2"
                    maxlength="256"
                  >
                </td>
                <td class="pr-2">
                  <input
                    v-model="object.public_id"
                    :aria-label="t('ui.publicId')"
                    class="h-8 w-full rounded-md border border-input bg-background px-2"
                    maxlength="80"
                  >
                </td>
                <td class="pr-2">
                  <input
                    v-model="object.display_name"
                    :aria-label="t('ui.publicName')"
                    class="h-8 w-full rounded-md border border-input bg-background px-2"
                    maxlength="120"
                  >
                </td>
                <td>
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
            class="inline-flex items-center gap-2 text-sm text-muted-foreground hover:text-foreground"
          >
            {{ t('ui.publicStatusPage') }}<ArrowUpRight class="h-4 w-4" />
          </RouterLink>
          <button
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
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import {
  AlertTriangle, ArrowUpRight, ChevronLeft, ChevronRight, Globe,
  LoaderCircle, Plus, RefreshCw, Save, Search, Trash2, X,
} from 'lucide-vue-next'
import Badge from '@/components/ui/badge.vue'
import Card from '@/components/ui/card.vue'
import Dialog from '@/components/ui/dialog/Dialog.vue'
import { useI18n } from '@/i18n'
import { browserTimezone } from '@/features/overview/query'
import {
  getAdminHealthObject, getAdminHealthObjects, getAdminHealthSummary, getHealthPublication,
  getPublicHealthObject, getPublicHealthObjects, getPublicHealthSummaryV2, saveHealthPublication,
  getUserHealthObject, getUserHealthObjects, getUserHealthSummary,
  type AdminHealthObject, type HealthMeta, type HealthObjectFilter, type HealthObjectKind,
  type HealthObjectsPage, type HealthPublication, type HealthQuery, type HealthSummaryV2,
  type HealthTimelineBucket, type HealthWindow, type PublicHealthObject,
  type PublicHealthObjectKind, type PublicHealthQuery, type ServiceHealthStatus,
} from '@/api/endpoints/health-v2'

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
const windowOptions = computed<Array<{ value: HealthWindow; label: string }>>(() => [
  { value: '1h', label: t('health.window.1h') },
  { value: '6h', label: t('health.window.6h') },
  { value: '24h', label: t('health.window.24h') },
  { value: '72h', label: t('health.window.72h') },
])
const filterOptions = computed<Array<{ value: HealthObjectFilter; label: string }>>(() => [
  { value: 'all', label: t('health.filter.all') },
  { value: 'active', label: t('health.filter.active') },
  { value: 'unhealthy', label: t('health.filter.unhealthy') },
])

const kind = computed<HealthObjectKind>(() => tabs.value.find(tab => tab.kind === route.query.kind)?.kind ?? 'api_format')
const window = computed<HealthWindow>(() => ['1h', '6h', '24h', '72h'].includes(String(route.query.window)) ? route.query.window as HealthWindow : '6h')
const filter = computed<HealthObjectFilter>(() => ['all', 'active', 'unhealthy'].includes(String(route.query.filter)) ? route.query.filter as HealthObjectFilter : 'all')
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
const inspectedBucketIndex = ref<number | null>(null)

const showVolumeMetrics = computed(() => props.isAdmin)
const adminDetail = computed(() => detail.value && 'attempts' in detail.value ? detail.value as AdminHealthObject : null)
const inspectedBucket = computed<HealthTimelineBucket | null>(() => {
  if (inspectedBucketIndex.value == null || !detail.value) return null
  return detail.value.timeline[inspectedBucketIndex.value] ?? null
})
const summaryTimeline = computed<HealthTimelineBucket[]>(() => summary.value?.timeline ?? summary.value?.requests.timeline ?? [])
const activeObjectCount = computed(() => {
  if (!summary.value) return 0
  if (typeof summary.value.active_object_count === 'number') return summary.value.active_object_count
  return Math.max(0, summary.value.object_count - summary.value.unknown_count)
})
const idleObjectCount = computed(() => {
  if (!summary.value) return 0
  if (typeof summary.value.idle_object_count === 'number') return summary.value.idle_object_count
  return Math.max(0, summary.value.object_count - activeObjectCount.value)
})
const isProviderAttemptSummary = computed(() =>
  kind.value === 'provider'
  && summary.value?.requests.metric_basis === 'attempts',
)
const summaryTrafficVolume = computed(() => {
  if (!summary.value) return 0
  if (isProviderAttemptSummary.value && summary.value.attempts) {
    const a = summary.value.attempts
    return a.succeeded_count + a.failed_count + a.in_progress_count + a.cancelled_count
  }
  return summary.value.requests.request_count ?? 0
})

let controller: AbortController | null = null
let detailController: AbortController | null = null
let loadVersion = 0
let detailVersion = 0
let refreshTimer: ReturnType<typeof setTimeout> | undefined
let searchTimer: ReturnType<typeof setTimeout> | undefined
let lastLoadedKind: HealthObjectKind | null = null

const summaryQuery = computed<HealthQuery>(() => ({ kind: kind.value, window: window.value, limit: 25, offset: offset.value }))
const objectsQuery = computed<HealthQuery>(() => ({
  ...summaryQuery.value,
  ...(search.value ? { search: search.value } : {}),
  ...(filter.value !== 'all' ? { filter: filter.value } : {}),
}))

function setQuery(patch: Record<string, string | undefined>, push = false) {
  void router[push ? 'push' : 'replace']({ query: { ...route.query, ...patch } })
}
function selectTab(nextKind: HealthObjectKind) {
  clearTimeout(searchTimer)
  searchInput.value = ''
  setQuery({ kind: nextKind, offset: undefined, object: undefined, search: undefined, filter: undefined }, true)
}
function selectWindow(nextWindow: HealthWindow) {
  if (nextWindow === window.value) return
  setQuery({ window: nextWindow, offset: undefined, object: undefined })
}
function selectFilter(nextFilter: HealthObjectFilter) {
  if (nextFilter === filter.value) return
  setQuery({ filter: nextFilter === 'all' ? undefined : nextFilter, offset: undefined })
}
function clearSearch() {
  clearTimeout(searchTimer)
  searchInput.value = ''
  if (search.value) setQuery({ search: undefined, offset: undefined })
}
function selectObject(id: string) { setQuery({ object: id }, true) }
function closeDetail(open: boolean) {
  if (!open) {
    inspectedBucketIndex.value = null
    setQuery({ object: undefined })
  }
}

function formatPercentage(value: number | null | undefined) {
  return value == null ? '—' : `${(value * 100).toFixed(2)}%`
}
function durationMs(value: number | null | undefined) {
  if (value == null || !Number.isFinite(value)) return '—'
  if (Math.abs(value) < 1000) return `${Math.round(value).toLocaleString()} ms`
  return `${(value / 1000).toFixed(Math.abs(value) < 10_000 ? 2 : 1)} s`
}
function dateTime(value: string) {
  return new Date(value).toLocaleString(locale.value, { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
}
function shortTime(value: string) {
  return new Date(value).toLocaleTimeString(locale.value, { hour: '2-digit', minute: '2-digit' })
}
function statusLabel(status: ServiceHealthStatus) {
  return {
    healthy: t('health.status.healthy'),
    degraded: t('health.status.degraded'),
    unavailable: t('health.status.unavailable'),
    unknown: t('chart.unknown'),
  }[status]
}
function objectStatusLabel(object: PublicHealthObject | AdminHealthObject): string {
  if (object.status !== 'unknown') return statusLabel(object.status)
  if (object.coverage.sample_status === 'empty') return t('health.status.idle')
  if (object.coverage.sample_status === 'insufficient') return t('health.status.lowSample')
  return t('chart.unknown')
}
function statusBadgeVariant(status: ServiceHealthStatus): 'success' | 'warning' | 'destructive' | 'secondary' {
  return {
    healthy: 'success' as const,
    degraded: 'warning' as const,
    unavailable: 'destructive' as const,
    unknown: 'secondary' as const,
  }[status]
}
function statusDotColor(status: ServiceHealthStatus) {
  return {
    healthy: 'bg-emerald-500',
    degraded: 'bg-amber-500',
    unavailable: 'bg-red-500',
    unknown: 'bg-muted-foreground/50',
  }[status]
}
function statusBarColor(status: ServiceHealthStatus) {
  return {
    healthy: 'bg-emerald-500',
    degraded: 'bg-amber-500',
    unavailable: 'bg-red-500',
    unknown: 'bg-muted-foreground/20',
  }[status]
}
function bannerCardClass(status: ServiceHealthStatus) {
  return {
    healthy: 'border-emerald-500/25 bg-emerald-500/[0.04]',
    degraded: 'border-amber-500/30 bg-amber-500/[0.05]',
    unavailable: 'border-red-500/30 bg-red-500/[0.05]',
    unknown: 'border-border bg-muted/20',
  }[status]
}
function bannerHeadline(status: ServiceHealthStatus) {
  return {
    healthy: t('health.banner.healthy'),
    degraded: t('health.banner.degraded'),
    unavailable: t('health.banner.unavailable'),
    unknown: t('health.banner.unknown'),
  }[status]
}
function availabilityTextColor(value: number | null | undefined) {
  if (value == null) return 'text-muted-foreground'
  if (value >= 0.99) return 'text-emerald-600 dark:text-emerald-400'
  if (value >= 0.95) return 'text-amber-600 dark:text-amber-400'
  return 'text-red-600 dark:text-red-400'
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
function windowDivergenceHint(object: PublicHealthObject | AdminHealthObject): { text: string; className: string } | null {
  if (object.status === 'healthy' && object.window_status === 'unavailable') {
    return { text: t('health.table.windowHadIssues'), className: 'text-amber-600 dark:text-amber-400' }
  }
  if (object.status === 'healthy' && object.window_status === 'degraded') {
    return { text: t('health.table.windowHadDegraded'), className: 'text-muted-foreground' }
  }
  if (!object.window_status && isLatestWindowHealthy(object)) {
    return { text: t('health.latestWindowHealthy'), className: 'text-emerald-600 dark:text-emerald-400' }
  }
  return null
}
function openCircuitSummary(object: PublicHealthObject | AdminHealthObject): string | null {
  if (!('circuit_breaker' in object) || !object.circuit_breaker || object.circuit_breaker.open_keys <= 0) return null
  return t('health.table.circuitOpen', {
    open: object.circuit_breaker.open_keys,
    total: object.circuit_breaker.active_keys,
  })
}
function recentAvailabilitySubtext(object: PublicHealthObject | AdminHealthObject): string | null {
  const recent = object.recent_availability?.value
  const overall = object.service_availability.value
  if (recent == null || overall == null) return null
  if (Math.abs(recent - overall) < 0.005) return null
  return t('health.table.recentAvailability', { rate: formatPercentage(recent) })
}
function objectVolume(object: PublicHealthObject | AdminHealthObject): number {
  if (object.metric_basis === 'attempts' && 'attempts' in object) {
    const a = object.attempts
    return a.succeeded_count + a.failed_count + a.in_progress_count + a.cancelled_count
  }
  return object.request_count ?? 0
}
function objectFailedCount(object: PublicHealthObject | AdminHealthObject): number {
  if (object.metric_basis === 'attempts' && 'attempts' in object) {
    return object.attempts.failed_count
  }
  return Math.max(0, (object.service_availability.denominator ?? 0) - (object.service_availability.numerator ?? 0))
}
function objectInProgressCount(object: PublicHealthObject | AdminHealthObject): number {
  if ('attempts' in object) return object.attempts.in_progress_count
  return 0
}
function bucketTooltip(bucket: HealthTimelineBucket) {
  const from = dateTime(bucket.from)
  const to = shortTime(bucket.to)
  const total = bucket.service_availability.denominator
  const ok = bucket.service_availability.numerator
  const value = bucket.service_availability.value
  if (value == null || (total != null && total === 0)) {
    return t('health.timeline.bucketEmpty', { from, to })
  }
  if (showVolumeMetrics.value && total != null && ok != null) {
    return t('health.timeline.bucketDetail', {
      from,
      to,
      status: statusLabel(bucket.status),
      rate: formatPercentage(value),
      ok: ok.toLocaleString(),
      total: total.toLocaleString(),
    })
  }
  return t('health.timeline.bucketSummary', {
    from,
    to,
    status: statusLabel(bucket.status),
    rate: formatPercentage(value),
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
    const nextPage = props.isAdmin
      ? await getAdminHealthObjects(objectsQuery.value, controller.signal)
      : props.publicPage
        ? await getPublicHealthObjects(objectsQuery.value as PublicHealthQuery, controller.signal)
        : await getUserHealthObjects(objectsQuery.value as PublicHealthQuery, controller.signal)

    if (version !== loadVersion) return

    let nextSummary = nextPage.data.summary ?? null
    if (!nextSummary) {
      const summaryEnvelope = props.isAdmin
        ? await getAdminHealthSummary(summaryQuery.value, controller.signal)
        : props.publicPage
          ? await getPublicHealthSummaryV2(summaryQuery.value as PublicHealthQuery, controller.signal)
          : await getUserHealthSummary(summaryQuery.value as PublicHealthQuery, controller.signal)
      if (version !== loadVersion) return
      nextSummary = summaryEnvelope.data
    }

    summary.value = nextSummary
    page.value = nextPage.data
    meta.value = nextPage.meta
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
  detailError.value = ''
  inspectedBucketIndex.value = null
  if (!selectedId.value) {
    detail.value = null
    detailLoading.value = false
    return
  }
  const cached = page.value?.items.find(item => item.id === selectedId.value) ?? null
  detail.value = cached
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
    if (version === detailVersion && !detailController.signal.aborted && !detail.value) {
      detailError.value = t('health.detailUnavailable')
    }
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
watch([kind, window, filter, offset, search, () => props.isAdmin, () => props.publicPage], () => {
  if (lastLoadedKind !== kind.value) {
    lastLoadedKind = kind.value
    summary.value = null
    page.value = null
  }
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

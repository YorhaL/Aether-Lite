<script setup lang="ts" generic="Row">
/**
 * One column definition renders both the desktop table and the mobile cards.
 *
 * Every column is rendered through a `cell-<key>` slot (`{ row, index, mobile }`),
 * so a page writes each cell once; `mobile` lets a cell pick a compact variant.
 * On mobile each column is placed by its `mobile` role:
 * - `title`: stacked in the card's main column (top left)
 * - `badge`: top right, next to the title
 * - `meta`: one muted inline row under the title
 * - `field`: a labelled value in a two-column grid (default)
 * - `actions`: a right-aligned row at the bottom of the card
 * - `hidden`: desktop only
 *
 * A column with `customHead` renders its own header cell through `head-<key>`
 * (e.g. a sortable/filterable `<th>`). The `no-rows` slot is shown inside the
 * table (headers stay visible, e.g. for filter controls) when `rows` is empty
 * but the page is not in its `empty` state.
 */
import { Comment, computed, useSlots } from 'vue'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui'
import { cn } from '@/lib/utils'
import ResponsiveTableLayout, { type ResponsiveBreakpoint } from './ResponsiveTableLayout.vue'

export type MobileColumnRole = 'title' | 'badge' | 'meta' | 'field' | 'actions' | 'hidden'

export interface DataColumn {
  key: string
  label?: string
  headerClass?: string
  cellClass?: string
  mobile?: MobileColumnRole
  /** Label shown next to a mobile `field`; defaults to `label`. */
  mobileLabel?: string
  /** Render the whole header cell through the `head-<key>` slot. */
  customHead?: boolean
  /** Clicks inside this desktop cell (padding included) never reach the row. */
  stopClick?: boolean
}

const props = withDefaults(
  defineProps<{
    columns: DataColumn[]
    rows: Row[]
    rowKey: keyof Row | ((row: Row, index: number) => string | number)
    title?: string
    description?: string
    loading?: boolean
    empty?: boolean
    breakpoint?: ResponsiveBreakpoint
    cardClass?: string
    headerClass?: string
    desktopClass?: string
    tableClass?: string
    rowClass?: string | ((row: Row) => string | undefined)
    mobileRowClass?: string | ((row: Row) => string | undefined)
    clickable?: boolean
  }>(),
  {
    title: undefined,
    description: undefined,
    loading: false,
    empty: false,
    breakpoint: 'xl',
    cardClass: undefined,
    headerClass: undefined,
    desktopClass: 'overflow-x-auto',
    tableClass: undefined,
    rowClass: undefined,
    mobileRowClass: undefined,
    clickable: false,
  }
)

const emit = defineEmits<{
  'row-click': [row: Row, event: MouseEvent]
  'row-mousedown': [row: Row, event: MouseEvent]
}>()

const slots = useSlots()

function keyOf(row: Row, index: number): string | number {
  if (typeof props.rowKey === 'function') return props.rowKey(row, index)
  return row[props.rowKey] as unknown as string | number
}

function classFor(
  value: string | ((row: Row) => string | undefined) | undefined,
  row: Row
): string | undefined {
  return typeof value === 'function' ? value(row) : value
}

function byRole(role: MobileColumnRole): DataColumn[] {
  return props.columns.filter((column) => (column.mobile ?? 'field') === role)
}

const titleColumns = computed(() => byRole('title'))
const badgeColumns = computed(() => byRole('badge'))
const metaColumns = computed(() => byRole('meta'))
const fieldColumns = computed(() => byRole('field'))
const actionColumns = computed(() => byRole('actions'))
/** Whether any action cell renders content for `row` (skips an empty actions row). */
function hasMobileActions(row: Row, index: number): boolean {
  return actionColumns.value.some((column) => {
    const nodes = slots[`cell-${column.key}`]?.({ row, index, mobile: true }) ?? []
    return nodes.some((node) => node.type !== Comment)
  })
}

const hasMobileTop = computed(
  () => titleColumns.value.length > 0 || badgeColumns.value.length > 0
)
</script>

<template>
  <ResponsiveTableLayout
    :title="title"
    :description="description"
    :loading="loading"
    :empty="empty"
    :breakpoint="breakpoint"
    :card-class="cardClass"
    :header-class="headerClass"
    :desktop-class="desktopClass"
  >
    <template
      v-if="slots.header"
      #header
    >
      <slot name="header" />
    </template>
    <template
      v-if="slots.title"
      #title
    >
      <slot name="title" />
    </template>
    <template
      v-if="slots.actions"
      #actions
    >
      <slot name="actions" />
    </template>
    <template
      v-if="slots['before-content']"
      #before-content
    >
      <slot name="before-content" />
    </template>
    <template
      v-if="slots.loading"
      #loading
    >
      <slot name="loading" />
    </template>
    <template #empty>
      <slot name="empty" />
    </template>

    <template #desktop>
      <Table :class="tableClass">
        <TableHeader>
          <TableRow class="border-b border-border/60 hover:bg-transparent">
            <template
              v-for="column in columns"
              :key="column.key"
            >
              <slot
                v-if="column.customHead && slots[`head-${column.key}`]"
                :name="`head-${column.key}`"
                :column="column"
              />
              <TableHead
                v-else
                :class="cn('h-12 font-semibold', column.headerClass)"
              >
                <slot
                  :name="`header-${column.key}`"
                  :column="column"
                >
                  {{ column.label }}
                </slot>
              </TableHead>
            </template>
          </TableRow>
        </TableHeader>
        <TableBody>
          <TableRow v-if="rows.length === 0 && slots['no-rows']">
            <TableCell
              :colspan="columns.length"
              class="py-12"
            >
              <slot name="no-rows" />
            </TableCell>
          </TableRow>
          <TableRow
            v-for="(row, index) in rows"
            :key="keyOf(row, index)"
            :class="cn('border-b border-border/40 hover:bg-muted/30 transition-colors', clickable && 'cursor-pointer', classFor(rowClass, row))"
            @mousedown="emit('row-mousedown', row, $event)"
            @click="emit('row-click', row, $event)"
          >
            <TableCell
              v-for="column in columns"
              :key="column.key"
              :class="cn('py-4', column.cellClass)"
              @click="column.stopClick && $event.stopPropagation()"
            >
              <slot
                :name="`cell-${column.key}`"
                :row="row"
                :index="index"
                :mobile="false"
              />
            </TableCell>
          </TableRow>
        </TableBody>
      </Table>
    </template>

    <template #mobile>
      <div class="divide-y divide-border/40">
        <div
          v-if="rows.length === 0 && slots['no-rows']"
          class="py-8"
        >
          <slot name="no-rows" />
        </div>
        <div
          v-for="(row, index) in rows"
          :key="keyOf(row, index)"
          :class="cn('p-4 space-y-3 transition-colors', clickable && 'cursor-pointer hover:bg-muted/30', classFor(mobileRowClass, row))"
          @click="emit('row-click', row, $event)"
        >
          <div
            v-if="hasMobileTop"
            class="flex items-start justify-between gap-3"
          >
            <div class="min-w-0 flex-1 space-y-1">
              <div
                v-for="column in titleColumns"
                :key="column.key"
              >
                <slot
                  :name="`cell-${column.key}`"
                  :row="row"
                  :index="index"
                  :mobile="true"
                />
              </div>
            </div>
            <div
              v-if="badgeColumns.length > 0"
              class="flex shrink-0 flex-wrap items-center justify-end gap-1"
            >
              <template
                v-for="column in badgeColumns"
                :key="column.key"
              >
                <slot
                  :name="`cell-${column.key}`"
                  :row="row"
                  :index="index"
                  :mobile="true"
                />
              </template>
            </div>
          </div>

          <div
            v-if="metaColumns.length > 0"
            class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground"
          >
            <template
              v-for="column in metaColumns"
              :key="column.key"
            >
              <slot
                :name="`cell-${column.key}`"
                :row="row"
                :index="index"
                :mobile="true"
              />
            </template>
          </div>

          <dl
            v-if="fieldColumns.length > 0"
            class="grid grid-cols-2 gap-x-3 gap-y-2 text-xs"
          >
            <div
              v-for="column in fieldColumns"
              :key="column.key"
              class="min-w-0"
            >
              <dt class="text-muted-foreground">
                {{ column.mobileLabel ?? column.label }}
              </dt>
              <dd class="mt-0.5 min-w-0 text-foreground">
                <slot
                  :name="`cell-${column.key}`"
                  :row="row"
                  :index="index"
                  :mobile="true"
                />
              </dd>
            </div>
          </dl>

          <div
            v-if="hasMobileActions(row, index)"
            class="flex flex-wrap items-center justify-end gap-1"
            @click.stop
          >
            <template
              v-for="column in actionColumns"
              :key="column.key"
            >
              <slot
                :name="`cell-${column.key}`"
                :row="row"
                :index="index"
                :mobile="true"
              />
            </template>
          </div>
        </div>
      </div>
    </template>

    <template
      v-if="slots.footer"
      #footer
    >
      <slot name="footer" />
    </template>
    <template
      v-if="slots.pagination"
      #pagination
    >
      <slot name="pagination" />
    </template>
  </ResponsiveTableLayout>
</template>

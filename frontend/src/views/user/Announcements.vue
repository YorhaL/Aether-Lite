<template>
  <div class="space-y-6 pb-8">
    <ResponsiveDataTable
      :title="t('nav.announcements')"
      :description="isAdmin ? t('ui.manageSystemAnnouncementsAndNotifications') : t('ui.viewSystemAnnouncementsAndNotifications')"
      :columns="columns"
      :rows="announcements"
      row-key="id"
      :loading="loading"
      :empty="announcements.length === 0"
      :row-class="announcementRowClass"
      :mobile-row-class="announcementRowClass"
      clickable
      @row-click="viewAnnouncementDetail"
    >
      <template #actions>
        <Badge
          v-if="unreadCount > 0"
          variant="default"
          class="px-3 py-1"
        >
          {{ unreadCount }} {{ t('ui.unread') }}
        </Badge>
        <div
          v-if="unreadCount > 0"
          class="hidden sm:block h-4 w-px bg-border"
        />
        <Button
          v-if="isAdmin"
          variant="ghost"
          size="icon"
          class="h-8 w-8"
          :title="t('ui.newAnnouncement')"
          @click="openCreateDialog"
        >
          <Plus class="w-3.5 h-3.5" />
        </Button>
        <RefreshButton
          :loading="loading"
          @click="loadAnnouncements(currentPage)"
        />
      </template>

      <template #loading>
        <div class="flex items-center justify-center py-12">
          <Loader2 class="w-8 h-8 animate-spin text-primary" />
        </div>
      </template>

      <template #empty>
        <div class="flex flex-col items-center justify-center py-12 text-center">
          <Bell class="h-12 w-12 text-muted-foreground mb-3" />
          <h3 class="text-sm font-medium text-foreground">
            {{ t('ui.noAnnouncements') }}
          </h3>
          <p class="text-xs text-muted-foreground mt-1">
            {{ t('ui.noAnnouncementsHaveBeenPublishedYet') }}
          </p>
        </div>
      </template>

      <template #cell-type="{ row: announcement }">
        <div class="flex flex-col items-center gap-1">
          <component
            :is="getTypeMeta(announcement.type).icon"
            class="w-5 h-5"
            :class="getTypeMeta(announcement.type).iconColor"
          />
          <span
            class="text-xs font-medium"
            :class="getTypeMeta(announcement.type).textColor"
          >
            {{ t(getTypeMeta(announcement.type).labelKey) }}
          </span>
        </div>
      </template>

      <template #cell-summary="{ row: announcement, mobile }">
        <div :class="mobile ? 'space-y-2' : 'flex-1 min-w-0'">
          <div :class="mobile ? 'flex items-center gap-2' : 'flex items-center gap-2 mb-1'">
            <component
              :is="getTypeMeta(announcement.type).icon"
              v-if="mobile"
              class="w-4 h-4 shrink-0"
              :class="getTypeMeta(announcement.type).iconColor"
            />
            <span
              translate="no"
              :class="mobile ? 'font-medium text-sm' : 'text-sm font-medium text-foreground'"
            >{{ announcement.title }}</span>
            <Badge
              v-if="announcement.requires_ack"
              variant="outline"
              :class="mobile ? 'text-[10px] shrink-0' : 'text-[10px] px-1.5 py-0'"
            >
              {{ popupReminderLabel }}
            </Badge>
            <Pin
              v-if="announcement.is_pinned"
              :class="mobile ? 'w-3.5 h-3.5 text-muted-foreground shrink-0' : 'w-3.5 h-3.5 text-muted-foreground flex-shrink-0'"
            />
          </div>
          <p
            translate="no"
            :class="mobile ? 'text-xs text-muted-foreground line-clamp-2' : 'text-xs text-muted-foreground line-clamp-1'"
          >
            {{ getPlainText(announcement.content) }}
          </p>
        </div>
      </template>

      <template #cell-author="{ row: announcement }">
        <span>{{ announcement.author.username }}</span>
      </template>

      <template #cell-createdAt="{ row: announcement, mobile }">
        <span><template v-if="mobile">· </template>{{ formatTimeAgo(announcement.created_at) }}</span>
      </template>

      <template #cell-status="{ row: announcement, mobile }">
        <Badge
          :variant="announcement.is_read ? 'secondary' : 'default'"
          :class="mobile ? 'text-xs shrink-0' : 'text-xs px-2.5 py-0.5'"
        >
          {{ announcement.is_read ? t('ui.read') : t('ui.unread4d0680f') }}
        </Badge>
      </template>

      <template #cell-pinned="{ row: announcement, mobile }">
        <div
          :class="mobile ? 'flex items-center gap-2' : 'flex items-center justify-center'"
          @click.stop
        >
          <span
            v-if="mobile"
            class="text-xs text-muted-foreground"
          >{{ t('ui.pin') }}</span>
          <Switch
            :model-value="announcement.is_pinned"
            :class="mobile ? 'data-[state=checked]:bg-emerald-500 scale-75' : 'data-[state=checked]:bg-emerald-500'"
            @update:model-value="toggleAnnouncementField(announcement, 'is_pinned', $event)"
          />
        </div>
      </template>

      <template #cell-active="{ row: announcement, mobile }">
        <div
          :class="mobile ? 'flex items-center gap-2' : 'flex items-center justify-center'"
          @click.stop
        >
          <span
            v-if="mobile"
            class="text-xs text-muted-foreground"
          >{{ t('ui.enablef4f0ead') }}</span>
          <Switch
            :model-value="announcement.is_active"
            :class="mobile ? 'data-[state=checked]:bg-primary scale-75' : 'data-[state=checked]:bg-primary'"
            @update:model-value="toggleAnnouncementField(announcement, 'is_active', $event)"
          />
        </div>
      </template>

      <template #cell-actions="{ row: announcement, mobile }">
        <div
          :class="mobile ? 'flex items-center gap-1 ml-auto' : 'flex items-center justify-center gap-1'"
          @click.stop
        >
          <Button
            variant="ghost"
            size="icon"
            :class="mobile ? 'h-7 w-7' : 'h-8 w-8'"
            @click="openEditDialog(announcement)"
          >
            <SquarePen :class="mobile ? 'w-3.5 h-3.5' : 'w-4 h-4'" />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            :class="mobile ? 'h-7 w-7 hover:text-destructive' : 'h-9 w-9 hover:bg-rose-500/10 hover:text-rose-600'"
            @click="confirmDelete(announcement)"
          >
            <Trash2 :class="mobile ? 'w-3.5 h-3.5' : 'w-4 h-4'" />
          </Button>
        </div>
      </template>

      <template #pagination>
        <Pagination
          v-if="!loading && total > 0"
          :current="currentPage"
          :total="total"
          :page-size="pageSize"
          cache-key="announcements-page-size"
          @update:current="loadAnnouncements($event)"
          @update:page-size="pageSize = $event; loadAnnouncements(1)"
        />
      </template>
    </ResponsiveDataTable>

    <Dialog
      v-model="dialogOpen"
      size="xl"
    >
      <template #header>
        <div class="border-b border-border px-6 py-4">
          <div class="flex items-center gap-3">
            <div class="flex h-9 w-9 items-center justify-center rounded-lg bg-primary/10 flex-shrink-0">
              <Bell class="h-5 w-5 text-primary" />
            </div>
            <div class="flex-1 min-w-0">
              <h3 class="text-lg font-semibold text-foreground leading-tight">
                {{ editingAnnouncement ? t('ui.editAnnouncement') : t('ui.newAnnouncement') }}
              </h3>
              <p class="text-xs text-muted-foreground">
                {{ editingAnnouncement ? t('ui.editAnnouncementContentAndSettings') : t('ui.publishANewSystemAnnouncement') }}
              </p>
            </div>
          </div>
        </div>
      </template>

      <form
        class="space-y-4"
        @submit.prevent="saveAnnouncement"
      >
        <div class="space-y-2">
          <Label
            for="title"
            class="text-sm font-medium"
          >{{ t('ui.title') }}</Label>
          <Input
            id="title"
            v-model="formData.title"
            :placeholder="t('ui.enterAnnouncementTitle')"
            class="h-11"
            required
          />
        </div>

        <div class="space-y-2">
          <Label
            for="content"
            class="text-sm font-medium"
          >{{ t('ui.contentMarkdownSupported') }}</Label>
          <Textarea
            id="content"
            v-model="formData.content"
            :placeholder="t('ui.enterAnnouncementContentInMarkdown')"
            rows="10"
            required
          />
        </div>

        <div class="grid grid-cols-2 gap-4">
          <div class="space-y-2">
            <Label
              for="type"
              class="text-sm font-medium"
            >{{ t('ui.typeba40014') }}</Label>
            <Select v-model="formData.type">
              <SelectTrigger
                id="type"
                class="h-11"
              >
                <SelectValue :placeholder="t('ui.selectType')" />
              </SelectTrigger>
              <SelectContent>
                <SelectItem
                  v-for="item in ANNOUNCEMENT_TYPES"
                  :key="item.value"
                  :value="item.value"
                >
                  {{ t(item.labelKey) }}
                </SelectItem>
              </SelectContent>
            </Select>
          </div>

          <div class="space-y-2">
            <Label
              for="priority"
              class="text-sm font-medium"
            >{{ t('ui.priority565d646') }}</Label>
            <Input
              id="priority"
              v-model.number="formData.priority"
              type="number"
              placeholder="0"
              class="h-11"
              min="0"
              max="10"
            />
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-x-6 gap-y-3 p-3 border rounded-lg bg-muted/50">
          <div class="flex items-center gap-2">
            <input
              id="pinned"
              v-model="formData.is_pinned"
              type="checkbox"
              class="h-4 w-4 rounded border-gray-300 cursor-pointer"
            >
            <Label
              for="pinned"
              class="cursor-pointer text-sm"
            >{{ t('ui.pinAnnouncement') }}</Label>
          </div>
          <div class="flex items-center gap-2">
            <input
              id="requires-ack"
              v-model="formData.requires_ack"
              type="checkbox"
              class="h-4 w-4 rounded border-gray-300 cursor-pointer"
            >
            <Label
              for="requires-ack"
              class="cursor-pointer text-sm"
            >{{ popupReminderLabel }}</Label>
          </div>
          <div
            v-if="editingAnnouncement"
            class="flex items-center gap-2"
          >
            <input
              id="active"
              v-model="formData.is_active"
              type="checkbox"
              class="h-4 w-4 rounded border-gray-300 cursor-pointer"
            >
            <Label
              for="active"
              class="cursor-pointer text-sm"
            >{{ t('ui.enablef4f0ead') }}</Label>
          </div>
        </div>
      </form>

      <template #footer>
        <Button
          :disabled="saving"
          class="h-10 px-5"
          @click="saveAnnouncement"
        >
          <Loader2
            v-if="saving"
            class="animate-spin h-4 w-4 mr-2"
          />
          {{ editingAnnouncement ? t('ui.save') : t('ui.create') }}
        </Button>
        <Button
          variant="outline"
          type="button"
          class="h-10 px-5"
          @click="dialogOpen = false"
        >
          {{ t('common.cancel') }}
        </Button>
      </template>
    </Dialog>

    <AlertDialog
      v-model="deleteDialogOpen"
      type="danger"
      :title="t('ui.confirmDeletion')"
      :description="t('ui.deleteAnnouncementValueThisCannotBeUndone', { value: deletingAnnouncement?.title ?? '' })"
      :confirm-text="t('ui.delete')"
      :loading="deleting"
      @confirm="deleteAnnouncement"
      @cancel="deleteDialogOpen = false"
    />

    <AnnouncementDialog
      v-model="detailDialogOpen"
      :announcement="viewingAnnouncement"
    />
  </div>
</template>

<script setup lang="ts">
import { ref, onMounted, computed, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useI18n, getI18nLocale } from '@/i18n'
import { formatTimeAgo } from '@/utils/format'
import { announcementApi, type AnnouncementKind, type UserAnnouncement } from '@/api/announcements'
import { useAuthStore } from '@/stores/auth'
import { useAnnouncementStore } from '@/stores/announcements'
import {
  Button,
  Badge,
  Input,
  Label,
  Textarea,
  Dialog,
  Pagination,
  RefreshButton,
  Switch,
} from '@/components/ui'
import Select from '@/components/ui/select.vue'
import SelectTrigger from '@/components/ui/select-trigger.vue'
import SelectValue from '@/components/ui/select-value.vue'
import SelectContent from '@/components/ui/select-content.vue'
import SelectItem from '@/components/ui/select-item.vue'
import { AlertDialog } from '@/components/common'
import AnnouncementDialog from '@/components/common/AnnouncementDialog.vue'
import ResponsiveDataTable, { type DataColumn } from '@/components/common/ResponsiveDataTable.vue'
import { Bell, AlertCircle, AlertTriangle, Info, Pin, Wrench, Loader2, Plus, SquarePen, Trash2 } from 'lucide-vue-next'
import { useToast } from '@/composables/useToast'
import { log } from '@/utils/logger'

const ANNOUNCEMENT_TYPES = [
  { value: 'info', icon: Info, iconColor: 'text-primary', textColor: 'text-primary', labelKey: 'ui.information' },
  { value: 'warning', icon: AlertTriangle, iconColor: 'text-yellow-500', textColor: 'text-yellow-600 dark:text-yellow-400', labelKey: 'ui.warning' },
  { value: 'maintenance', icon: Wrench, iconColor: 'text-orange-500', textColor: 'text-orange-600 dark:text-orange-400', labelKey: 'ui.maintenance' },
  { value: 'important', icon: AlertCircle, iconColor: 'text-red-500', textColor: 'text-red-600 dark:text-red-400', labelKey: 'ui.important' },
] as const

const ANNOUNCEMENT_TYPE_META = Object.fromEntries(ANNOUNCEMENT_TYPES.map(item => [item.value, item]))

/** A row: admins see every announcement, users their feed; both with read state. */
type Announcement = UserAnnouncement

function createDefaultFormData() {
  return {
    title: '',
    content: '',
    type: 'info' as AnnouncementKind,
    priority: 0,
    is_pinned: false,
    is_active: true,
    requires_ack: false,
  }
}

const { t } = useI18n()
const { success, error: showError } = useToast()
const authStore = useAuthStore()
const announcementStore = useAnnouncementStore()
const route = useRoute()
const router = useRouter()
const isAdmin = computed(() => authStore.isAdmin)
const popupReminderLabel = computed(() => (getI18nLocale() === 'zh-CN' ? '弹窗提醒' : 'Popup reminder'))

const columns = computed<DataColumn[]>(() => [
  { key: 'type', label: t('ui.typeba40014'), headerClass: 'w-[80px] text-center', cellClass: 'text-center', mobile: 'hidden' },
  { key: 'summary', label: t('ui.summary'), mobile: 'title' },
  { key: 'author', label: t('ui.publishedBy'), headerClass: 'w-[120px]', cellClass: 'text-sm text-muted-foreground', mobile: 'meta' },
  { key: 'createdAt', label: t('ui.publishedAt'), headerClass: 'w-[140px]', cellClass: 'text-xs text-muted-foreground', mobile: 'meta' },
  { key: 'status', label: t('ui.status6320b4a'), headerClass: 'w-[80px] text-center', cellClass: 'text-center', mobile: 'badge' },
  ...(isAdmin.value
    ? [
        { key: 'pinned', label: t('ui.pin'), headerClass: 'w-[80px] text-center', mobile: 'actions', stopClick: true },
        { key: 'active', label: t('ui.enablef4f0ead'), headerClass: 'w-[80px] text-center', mobile: 'actions', stopClick: true },
        { key: 'actions', label: t('ui.actionsed31fbb'), headerClass: 'w-[100px] text-center', mobile: 'actions', stopClick: true },
      ] satisfies DataColumn[]
    : []),
])

function announcementRowClass(announcement: Announcement): string {
  return announcement.is_read ? 'hover:bg-muted/30' : 'bg-primary/5 hover:bg-primary/10'
}

const announcements = ref<Announcement[]>([])
const loading = ref(false)
const total = ref(0)
const pageUnreadCount = ref(0)
const unreadCount = computed(() => announcementStore.unreadCount ?? pageUnreadCount.value)
const currentPage = ref(1)
const pageSize = ref(20)

const dialogOpen = ref(false)
const deleteDialogOpen = ref(false)
const detailDialogOpen = ref(false)
const editingAnnouncement = ref<Announcement | null>(null)
const deletingAnnouncement = ref<Announcement | null>(null)
const viewingAnnouncement = ref<Announcement | null>(null)
const saving = ref(false)
const deleting = ref(false)
const formData = ref(createDefaultFormData())

onMounted(() => loadAnnouncements())

watch(() => route.query.create, (value) => {
  if (value !== '1') return
  if (isAdmin.value) openCreateDialog()
  const query = { ...route.query }
  delete query.create
  void router.replace({ query })
}, { immediate: true })

watch([() => announcementStore.items, () => announcementStore.unreadCount], ([items, count]) => {
  const readStates = new Map(items.map(item => [item.id, item.is_read]))
  for (const announcement of announcements.value) {
    if (count === 0 && isCurrentAnnouncement(announcement)) announcement.is_read = true
    else announcement.is_read = readStates.get(announcement.id) ?? announcement.is_read
  }
})

async function loadAnnouncements(page = 1) {
  loading.value = true
  currentPage.value = page
  try {
    const paging = { limit: pageSize.value, offset: (page - 1) * pageSize.value }
    const response = isAdmin.value ? await announcementApi.list(paging) : await announcementApi.feed(paging)
    announcements.value = response.items
    total.value = response.total
    pageUnreadCount.value = response.unread_count
  } catch (error) {
    log.error('加载公告失败:', error)
    showError(t('ui.failedToLoadAnnouncements'))
  } finally {
    loading.value = false
  }
}

function isCurrentAnnouncement(announcement: Announcement) {
  const now = Date.now()
  return announcement.is_active
    && (!announcement.start_time || Date.parse(announcement.start_time) <= now)
    && (!announcement.end_time || Date.parse(announcement.end_time) >= now)
}

async function viewAnnouncementDetail(announcement: Announcement) {
  viewingAnnouncement.value = announcement
  detailDialogOpen.value = true
  if (!announcement.is_read && isCurrentAnnouncement(announcement)) {
    try {
      await announcementStore.markRead(announcement.id)
      if (!announcement.is_read) {
        announcement.is_read = true
        pageUnreadCount.value = Math.max(0, pageUnreadCount.value - 1)
      }
    } catch (error) {
      log.error('标记已读失败:', error)
    }
  }
}

function openCreateDialog() {
  editingAnnouncement.value = null
  formData.value = createDefaultFormData()
  dialogOpen.value = true
}

function openEditDialog(announcement: Announcement) {
  editingAnnouncement.value = announcement
  formData.value = {
    title: announcement.title,
    content: announcement.content,
    type: announcement.type,
    priority: announcement.priority,
    is_pinned: announcement.is_pinned,
    is_active: announcement.is_active,
    requires_ack: !!announcement.requires_ack,
  }
  dialogOpen.value = true
}

async function toggleAnnouncementField(
  announcement: Announcement,
  field: 'is_pinned' | 'is_active',
  newStatus: boolean
) {
  try {
    await announcementApi.update(announcement.id, { [field]: newStatus })
    announcement[field] = newStatus
    if (field === 'is_pinned') {
      success(newStatus ? t('ui.pinned') : t('ui.unpinned'))
    } else {
      success(newStatus ? t('ui.enableddfb8022') : t('ui.disabledbc5a87a'))
    }
    void announcementStore.refresh()
  } catch (error) {
    log.error(field === 'is_pinned' ? '更新置顶状态失败:' : '更新启用状态失败:', error)
    showError(field === 'is_pinned' ? t('ui.failedToUpdatePinStatus') : t('ui.failedToUpdateEnabledStatus'))
  }
}

async function saveAnnouncement() {
  if (!formData.value.title || !formData.value.content) {
    showError(t('ui.enterATitleAndContent'))
    return
  }
  saving.value = true
  try {
    if (editingAnnouncement.value) {
      await announcementApi.update(editingAnnouncement.value.id, formData.value)
      success(t('ui.announcementUpdated'))
    } else {
      await announcementApi.create(formData.value)
      success(t('ui.announcementCreated'))
    }
    dialogOpen.value = false
    void announcementStore.refresh()
    void loadAnnouncements(currentPage.value)
  } catch (error) {
    log.error('保存失败:', error)
    showError(t('ui.failedToSave'))
  } finally {
    saving.value = false
  }
}

function confirmDelete(announcement: Announcement) {
  deletingAnnouncement.value = announcement
  deleteDialogOpen.value = true
}

async function deleteAnnouncement() {
  if (!deletingAnnouncement.value) return
  deleting.value = true
  try {
    await announcementApi.remove(deletingAnnouncement.value.id)
    success(t('ui.announcementDeleted'))
    deleteDialogOpen.value = false
    void announcementStore.refresh()
    void loadAnnouncements(currentPage.value)
  } catch (error) {
    log.error('删除失败:', error)
    showError(t('ui.deletionFailed'))
  } finally {
    deleting.value = false
  }
}

function getTypeMeta(type: string) {
  return ANNOUNCEMENT_TYPE_META[type] ?? ANNOUNCEMENT_TYPES[0]
}

function getPlainText(content: string): string {
  return content.replace(/[#*_`~[\]()]/g, '').replace(/\n+/g, ' ').trim().substring(0, 200)
}
</script>

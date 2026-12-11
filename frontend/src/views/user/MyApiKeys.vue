<template>
  <div class="space-y-6 pb-8">
    <ResponsiveTableLayout
      :title="t('ui.myApiKeys')"
      :loading="loading"
      :empty="apiKeys.length === 0"
      breakpoint="md"
      desktop-class="overflow-x-auto scrollbar-thin"
      mobile-class="space-y-3 p-4"
    >
      <template #actions>
        <Button
          variant="ghost"
          size="icon"
          class="h-8 w-8"
          :title="t('ui.createNewApiKey')"
          @click="openCreateApiKeyDialog"
        >
          <Plus class="w-3.5 h-3.5" />
        </Button>
        <RefreshButton
          :loading="loading"
          @click="loadApiKeys"
        />
      </template>

      <template #loading>
        <div class="flex items-center justify-center py-12">
          <LoadingState :message="t('common.loading')" />
        </div>
      </template>

      <template #empty>
        <div class="flex items-center justify-center py-12">
          <EmptyState
            :title="t('ui.noApiKeys')"
            :description="t('ui.createYourFirstApiKeyToGetStarted')"
            :icon="Key"
          >
            <template #actions>
              <Button
                size="lg"
                class="shadow-lg shadow-primary/20"
                @click="openCreateApiKeyDialog"
              >
                <Plus class="mr-2 h-4 w-4" /> {{ t('ui.createNewApiKey') }}
              </Button>
            </template>
          </EmptyState>
        </div>
      </template>

      <template #desktop>
        <Table class="min-w-[820px]">
          <TableHeader>
            <TableRow class="border-b border-border/60 hover:bg-transparent">
              <TableHead class="min-w-[200px] h-12 font-semibold">
                {{ t('ui.keyName') }}
              </TableHead>
              <TableHead class="min-w-[160px] h-12 font-semibold">
                {{ t('ui.key') }}
              </TableHead>
              <TableHead class="min-w-[100px] h-12 font-semibold">
                {{ t('ui.costUsd') }}
              </TableHead>
              <TableHead class="min-w-[100px] h-12 font-semibold">
                {{ t('ui.requestCount') }}
              </TableHead>
              <TableHead class="min-w-[70px] h-12 font-semibold text-center">
                {{ t('ui.status6320b4a') }}
              </TableHead>
              <TableHead class="min-w-[100px] h-12 font-semibold">
                {{ t('ui.lastUsed') }}
              </TableHead>
              <TableHead class="min-w-[80px] h-12 font-semibold text-center">
                {{ t('ui.actionsed31fbb') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="apiKey in paginatedApiKeys"
              :key="apiKey.id"
              class="border-b border-border/40 hover:bg-muted/30 transition-colors"
            >
              <TableCell class="py-4">
                <div class="flex-1 min-w-0">
                  <div
                    class="text-sm font-semibold truncate"
                    :title="apiKey.name"
                  >
                    {{ apiKey.name }}
                  </div>
                  <div class="text-xs text-muted-foreground mt-0.5 truncate">
                    {{ t('ui.policyGroup') }}{{ apiKeyRoutingGroupName(apiKey) }}
                  </div>
                  <div class="text-xs text-muted-foreground mt-0.5">
                    {{ t('ui.createdAtdc4d662') }} {{ formatDateOnly(apiKey.created_at) }}
                  </div>
                  <div class="text-xs text-muted-foreground mt-0.5 truncate">
                    {{ t('ui.ipRestrictions') }}{{ formatIpRules(apiKey.ip_rules) }}
                  </div>
                </div>
              </TableCell>

              <TableCell class="py-4">
                <div class="flex items-center gap-1.5">
                  <code class="text-xs font-mono text-muted-foreground bg-muted/30 px-2 py-1 rounded">
                    {{ apiKey.key_display || 'sk-••••••••' }}
                  </code>
                  <Button
                    variant="ghost"
                    size="icon"
                    class="h-6 w-6"
                    :title="t('ui.copyFullKey')"
                    @click="copyApiKey(apiKey)"
                  >
                    <Copy class="h-3.5 w-3.5" />
                  </Button>
                </div>
              </TableCell>

              <TableCell class="py-3.5 whitespace-nowrap tabular-nums">
                <span class="text-sm font-semibold text-amber-600 dark:text-amber-500">
                  ${{ (apiKey.total_cost_usd || 0).toFixed(4) }}
                </span>
              </TableCell>

              <TableCell class="py-3.5 whitespace-nowrap tabular-nums">
                <div class="flex items-center gap-1.5">
                  <Activity class="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
                  <span class="text-sm font-medium text-foreground">
                    {{ formatNumber(apiKey.total_requests || 0) }}
                  </span>
                </div>
              </TableCell>

              <TableCell class="py-4 text-center">
                <div class="flex flex-col items-center gap-1">
                  <Badge
                    v-for="badge in getKeyBadges(apiKey, true)"
                    :key="badge.key"
                    :variant="badge.variant"
                    class="h-5 px-2 py-0 text-[10px] font-medium"
                  >
                    {{ badge.label }}
                  </Badge>
                </div>
              </TableCell>

              <TableCell class="py-3.5 whitespace-nowrap tabular-nums text-xs text-muted-foreground">
                {{ apiKey.last_used_at ? formatTimeAgo(apiKey.last_used_at) : t('ui.neverUsed') }}
              </TableCell>

              <TableCell class="py-4">
                <KeyActionButtons
                  :is-active="apiKey.is_active"
                  :disabled="apiKey.is_locked"
                  :disabled-title="t('ui.locked')"
                  show-cc-switch
                  :cc-switch-test-id="`ccswitch-open-${apiKey.id}`"
                  show-install
                  @cc-switch="openCcSwitchImportDialog(apiKey)"
                  @install="openInstallDialog(apiKey)"
                  @edit="openEditApiKeyDialog(apiKey)"
                  @toggle="toggleApiKey(apiKey)"
                  @delete="confirmDelete(apiKey)"
                />
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </template>

      <template #mobile>
        <Card
          v-for="apiKey in paginatedApiKeys"
          :key="apiKey.id"
          variant="default"
          class="group hover:shadow-md hover:border-primary/30 transition-all duration-200"
        >
          <div class="p-4">
            <div class="flex items-center justify-between mb-2">
              <div class="flex items-center gap-2 min-w-0 flex-1">
                <h3 class="text-sm font-semibold text-foreground truncate">
                  {{ apiKey.name }}
                </h3>
                <Badge
                  v-for="badge in getKeyBadges(apiKey, false)"
                  :key="badge.key"
                  :variant="badge.variant"
                  :class="badge.key === 'status' ? 'text-xs px-1.5 py-0' : 'text-[10px] px-1.5 py-0'"
                >
                  {{ badge.label }}
                </Badge>
              </div>
              <KeyActionButtons
                compact
                :is-active="apiKey.is_active"
                :disabled="apiKey.is_locked"
                :disabled-title="t('ui.locked')"
                show-cc-switch
                :cc-switch-test-id="`ccswitch-open-mobile-${apiKey.id}`"
                show-install
                show-copy
                @cc-switch="openCcSwitchImportDialog(apiKey)"
                @install="openInstallDialog(apiKey)"
                @edit="openEditApiKeyDialog(apiKey)"
                @copy="copyApiKey(apiKey)"
                @toggle="toggleApiKey(apiKey)"
                @delete="confirmDelete(apiKey)"
              />
            </div>

            <div class="space-y-1.5">
              <div class="text-xs text-muted-foreground truncate">
                {{ t('ui.policyGroup') }}{{ apiKeyRoutingGroupName(apiKey) }}
              </div>
              <div class="flex items-center gap-2 text-xs">
                <code class="font-mono text-muted-foreground">{{ apiKey.key_display || 'sk-••••••••' }}</code>
                <span class="text-muted-foreground">•</span>
                <span class="text-muted-foreground">
                  {{ apiKey.last_used_at ? formatTimeAgo(apiKey.last_used_at) : t('ui.neverUsed') }}
                </span>
              </div>
              <div class="flex items-center gap-3 text-xs">
                <span class="text-amber-600 dark:text-amber-500 font-semibold">
                  ${{ (apiKey.total_cost_usd || 0).toFixed(4) }}
                </span>
                <span class="text-muted-foreground">•</span>
                <span class="text-foreground font-medium">
                  {{ formatNumber(apiKey.total_requests || 0) }} {{ t('ui.times') }}
                </span>
                <span class="text-muted-foreground">•</span>
                <span class="text-muted-foreground">
                  {{ formatRateLimitSimple(apiKey.rate_limit) }}
                </span>
              </div>
              <div class="text-xs text-muted-foreground truncate">
                {{ t('ui.ipRestrictions') }}{{ formatIpRules(apiKey.ip_rules) }}
              </div>
            </div>
          </div>
        </Card>
      </template>

      <template #pagination>
        <Pagination
          v-if="apiKeys.length > 0"
          :current="currentPage"
          :total="apiKeys.length"
          :page-size="pageSize"
          cache-key="my-api-keys-page-size"
          @update:current="currentPage = $event"
          @update:page-size="pageSize = $event"
        />
      </template>
    </ResponsiveTableLayout>

    <!-- 创建/编辑 API 密钥对话框 -->
    <Dialog v-model="showCreateDialog">
      <template #header>
        <div class="border-b border-border px-6 py-4">
          <div class="flex items-center gap-3">
            <div class="flex h-9 w-9 items-center justify-center rounded-lg bg-primary/10 flex-shrink-0">
              <Key class="h-5 w-5 text-primary" />
            </div>
            <div class="flex-1 min-w-0">
              <h3 class="text-lg font-semibold text-foreground leading-tight">
                {{ editingApiKey ? t('ui.editApiKey') : t('ui.createApiKey') }}
              </h3>
              <p class="text-xs text-muted-foreground">
                {{ editingApiKey ? t('ui.updateTheKeyNameRateLimitAndConcurrencyLimit') : t('ui.createAKeyToAccessTheApi') }}
              </p>
            </div>
          </div>
        </div>
      </template>

      <div class="space-y-4">
        <div class="space-y-2">
          <Label
            for="key-name"
            class="text-sm font-semibold"
          >{{ t('ui.keyName') }}</Label>
          <Input
            id="key-name"
            v-model="keyForm.name"
            :placeholder="t('ui.eGProductionKey')"
            class="h-11 border-border/60"
            autocomplete="off"
            required
          />
          <p class="text-xs text-muted-foreground">
            {{ t('ui.useADescriptiveNameToIdentifyThisKey') }}
          </p>
        </div>

        <div class="space-y-2">
          <Label
            for="key-routing-group"
            class="text-sm font-semibold"
          >{{ t('ui.policyGroups') }}</Label>
          <Select
            v-model="keyForm.routingGroup"
            :disabled="routingGroupsLoading || Boolean(routingGroupsError) || creating"
          >
            <SelectTrigger
              id="key-routing-group"
              :aria-label="t('ui.policyGroups')"
              class="h-11 border-border/60"
            >
              <SelectValue>{{ selectedRoutingGroupLabel }}</SelectValue>
            </SelectTrigger>
            <SelectContent>
              <SelectItem :value="DEFAULT_ROUTING_GROUP">
                {{ t('ui.useDefaulta44f9f9') }}
              </SelectItem>
              <SelectItem
                v-if="unavailableRoutingGroup"
                :value="unavailableRoutingGroup.id"
                disabled
              >
                {{ unavailableRoutingGroup.name }}{{ t('ui.currentlyAssigned') }}
              </SelectItem>
              <SelectItem
                v-for="group in routingGroups"
                :key="group.id"
                :value="group.id"
              >
                {{ group.name }}{{ group.is_default ? ` ${t('ui.defaulte99c9aa')}` : '' }}
              </SelectItem>
            </SelectContent>
          </Select>
          <p
            v-if="routingGroupsLoading"
            class="text-xs text-muted-foreground"
          >
            {{ t('ui.loadingPolicyGroups') }}
          </p>
          <div
            v-else-if="routingGroupsError"
            class="flex items-center justify-between gap-2 text-xs text-muted-foreground"
          >
            <span role="status">{{ routingGroupsError }}{{ t('ui.theCurrentSelectionIsUnchanged') }}</span>
            <Button
              variant="ghost"
              size="sm"
              class="h-6 shrink-0 px-2 text-xs"
              @click="loadRoutingGroups"
            >
              {{ t('common.retry') }}
            </Button>
          </div>
          <p
            v-else
            class="text-xs text-muted-foreground"
          >
            {{ unavailableRoutingGroup ? t('ui.theCurrentGroupIsNoLongerAvailableSelectAnotherGroup') : routingGroups.length ? t('ui.chooseTheSchedulingAndBillingPolicyForThisKeyUse') : t('ui.noPolicyGroupsAreAvailableYouCanUseDefaultScheduling') }}
          </p>
        </div>

        <div class="space-y-2">
          <Label
            for="key-rate-limit"
            class="text-sm font-semibold"
          >{{ t('ui.rateLimitRequestsMin') }}</Label>
          <Input
            id="key-rate-limit"
            :model-value="keyForm.rateLimit ?? ''"
            type="number"
            min="0"
            max="10000"
            :placeholder="t('ui.leaveEmptyForUnlimited')"
            class="h-11 border-border/60"
            @update:model-value="(v) => keyForm.rateLimit = parseNumberInput(v, { min: 0, max: 10000 })"
          />
          <p class="text-xs text-muted-foreground">
            {{ t('ui.leaveEmptyForUnlimited') }}
          </p>
        </div>

        <div class="space-y-2">
          <Label
            for="key-concurrent-limit"
            class="text-sm font-semibold"
          >{{ t('ui.concurrencyLimit') }}</Label>
          <Input
            id="key-concurrent-limit"
            :model-value="keyForm.concurrentLimit ?? ''"
            type="number"
            min="0"
            max="10000"
            :placeholder="t('ui.0UnlimitedConcurrency')"
            class="h-11 border-border/60"
            @update:model-value="(v) => keyForm.concurrentLimit = parseNumberInput(v, { min: 0, max: 10000 })"
          />
          <p class="text-xs text-muted-foreground">
            {{ editingApiKey ? t('ui.leaveEmptyToKeepTheCurrentValueEnter0For') : t('ui.leaveEmptyForUnlimitedConcurrency0IsAlsoUnlimited') }}
          </p>
        </div>

        <div class="space-y-2">
          <Label
            for="key-daily-usage-limit"
            class="text-sm font-semibold"
          >{{ t('lite.text70beb2e4') }}</Label>
          <Input
            id="key-daily-usage-limit"
            :model-value="keyForm.dailyUsageLimitUsd ?? ''"
            type="number"
            min="0"
            step="0.01"
            :placeholder="t('lite.text8e8fefac')"
            class="h-11 border-border/60"
            @update:model-value="(v) => keyForm.dailyUsageLimitUsd = parseNumberInput(v, { allowFloat: true, min: 0 })"
          />
          <p class="text-xs text-muted-foreground">
            {{ t('lite.textcefae281') }}
          </p>
        </div>

        <div class="space-y-2">
          <Label
            for="key-ip-rules"
            class="text-sm font-semibold"
          >{{ t('ui.ipRestrictions477036d') }}</Label>
          <Input
            id="key-ip-rules"
            v-model="keyForm.ipRulesText"
            :placeholder="t('ui.eG20301131010000')"
            class="h-11 border-border/60"
            autocomplete="off"
          />
          <p class="text-xs text-muted-foreground">
            {{ t('ui.leaveEmptyForNoRestrictionSupportsIpCidrIpv4Wildcardsc2888de') }}
          </p>
        </div>

        <div class="rounded-lg border border-border/60 bg-muted/30 p-4">
          <div class="flex items-center justify-between gap-4">
            <div>
              <Label class="text-sm font-semibold">{{ t('ui.sensitiveInformationProtection') }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">
                {{ keyForm.redactionMode === 'inherit' ? t('ui.usesAccountSettingsByDefault') : t('ui.takesEffectAfterAnAdministratorEnablesThisFeature') }}
              </p>
            </div>
            <div class="flex items-center gap-2">
              <Button
                size="sm"
                :variant="keyForm.redactionMode === 'inherit' ? 'default' : 'outline'"
                @click="keyForm.redactionMode = 'inherit'"
              >
                {{ t('ui.useAccountSettings') }}
              </Button>
              <Button
                size="sm"
                :variant="keyForm.redactionMode === 'custom' ? 'default' : 'outline'"
                @click="keyForm.redactionMode = 'custom'"
              >
                {{ t('ui.separateConfiguration') }}
              </Button>
            </div>
          </div>
          <div
            v-if="keyForm.redactionMode === 'custom'"
            class="mt-4 flex items-center justify-between gap-4 border-t border-border/50 pt-4"
          >
            <div>
              <Label class="text-sm font-medium">{{ t('ui.enableProtection') }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">
                {{ t('ui.appliesOnlyToThisApiKey') }}
              </p>
            </div>
            <Switch v-model="keyForm.redactionEnabled" />
          </div>
          <div
            v-if="keyForm.redactionMode === 'custom' && keyForm.redactionEnabled"
            class="mt-4 flex items-center justify-between gap-4 border-t border-border/50 pt-4"
          >
            <div>
              <Label class="text-sm font-medium">{{ t('ui.placeholderNotes') }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">
                {{ t('ui.explainPlaceholderMeaningToTheModel') }}
              </p>
            </div>
            <Switch v-model="keyForm.redactionInjectNotice" />
          </div>
        </div>
      </div>

      <template #footer>
        <Button
          variant="outline"
          class="h-11 px-6"
          @click="closeApiKeyDialog"
        >
          {{ t('common.cancel') }}
        </Button>
        <Button
          class="h-11 px-6 shadow-lg shadow-primary/20"
          :disabled="creating"
          @click="saveApiKey"
        >
          <Loader2
            v-if="creating"
            class="animate-spin h-4 w-4 mr-2"
          />
          {{ creating ? (editingApiKey ? t('ui.saving') : t('ui.creating')) : (editingApiKey ? t('ui.save') : t('ui.create')) }}
        </Button>
      </template>
    </Dialog>

    <!-- 新密钥创建成功对话框 -->
    <CreatedSecretDialog
      v-model="showKeyDialog"
      :title="t('ui.createdSuccessfully')"
      :description="t('ui.storeItSecurelyAndDoNotShareIt')"
      :label="t('nav.apiKeys')"
      :secret-value="newKeyValue"
      :confirm-text="t('ui.confirmfac2a67')"
      @confirm="closeCreatedKeyDialog"
    >
      <template #footer-extra>
        <Button
          data-testid="ccswitch-open-created-key"
          variant="outline"
          class="h-10 px-5 gap-2"
          :disabled="!createdApiKey || !newKeyValue"
          @click="openCcSwitchImportDialogForCreatedKey"
        >
          <Download class="h-4 w-4" /> {{ t('ui.importIntoCcSwitch0e05066') }}
        </Button>
      </template>
    </CreatedSecretDialog>

    <!-- 导入 CC Switch 对话框 -->
    <Dialog
      v-model="showCcSwitchDialog"
      size="lg"
    >
      <template #header>
        <div class="border-b border-border px-6 py-4">
          <div class="flex items-center gap-3">
            <div class="flex h-9 w-9 items-center justify-center rounded-lg bg-primary/10 flex-shrink-0">
              <Download class="h-5 w-5 text-primary" />
            </div>
            <div class="flex-1 min-w-0">
              <h3 class="text-lg font-semibold text-foreground leading-tight">
                {{ t('ui.importIntoCcSwitch') }}
              </h3>
              <p class="text-xs text-muted-foreground truncate">
                {{ t('ui.currentKey') }}{{ selectedCcSwitchApiKey?.name || t('ui.notSelected') }}
              </p>
            </div>
          </div>
        </div>
      </template>

      <div class="space-y-5">
        <div class="rounded-lg border border-border/60 bg-muted/30 p-3 text-xs text-muted-foreground">
          {{ t('ui.selectAClientAndModelIdImportOpensCcSwitch') }}
        </div>

        <div class="space-y-2">
          <Label class="text-sm font-semibold">{{ t('ui.targetClient') }}</Label>
          <div class="grid grid-cols-2 sm:grid-cols-3 gap-2">
            <Button
              v-for="option in ccSwitchTargetOptions"
              :key="option.value"
              :data-testid="`ccswitch-target-${option.value}`"
              :variant="ccSwitchTargetApp === option.value ? 'default' : 'outline'"
              class="justify-start h-auto py-3"
              @click="selectCcSwitchTarget(option.value)"
            >
              {{ option.label }}
            </Button>
          </div>
        </div>

        <div class="space-y-2">
          <Label
            for="ccswitch-provider-name"
            class="text-sm font-semibold"
          >{{ t('ui.siteName') }}</Label>
          <Input
            id="ccswitch-provider-name"
            :model-value="ccSwitchProviderName"
            class="h-11 border-border/60"
            autocomplete="off"
            data-testid="ccswitch-provider-name"
            @update:model-value="updateCcSwitchProviderName"
          />
        </div>

        <div class="space-y-3">
          <Label class="text-sm font-semibold">
            {{ ccSwitchTargetApp === 'claude' ? t('ui.modelSelection') : t('ui.modelId') }}
          </Label>

          <div class="space-y-3">
            <div
              v-for="field in ccSwitchModelFields"
              :key="field.key"
              class="space-y-1.5"
            >
              <Label
                :for="`ccswitch-model-${field.key}`"
                class="text-xs font-medium text-muted-foreground"
              >
                {{ field.label }}
              </Label>
              <Select
                v-model="ccSwitchModelIds[field.key]"
                :disabled="!ccSwitchHasModelOptions"
              >
                <SelectTrigger
                  :id="`ccswitch-model-${field.key}`"
                  :data-testid="`ccswitch-model-select-${field.key}`"
                  class="h-11 rounded-2xl border-border/60 bg-card/80 font-mono text-xs"
                >
                  <SelectValue :placeholder="t('ui.selectModelId')" />
                </SelectTrigger>
                <SelectContent
                  class="max-w-[min(26rem,calc(100vw-4rem))] max-h-[22rem]"
                  :search-placeholder="t('ui.searchModelIds')"
                  :search-threshold="4"
                >
                  <SelectItem
                    v-for="model in ccSwitchModelOptions"
                    :key="model"
                    :value="model"
                    :text-value="model"
                    class="font-mono"
                  >
                    {{ model }}
                  </SelectItem>
                </SelectContent>
              </Select>
            </div>
          </div>

          <p class="text-xs text-muted-foreground">
            {{ ccSwitchModelHelpText }}
          </p>
          <p
            v-if="!ccSwitchPreparing && !ccSwitchHasModelOptions"
            class="text-xs text-destructive"
          >
            {{ t('ui.noModelsAvailableAskAnAdministratorToConfigureModelsBefore') }}
          </p>
        </div>

        <div
          v-if="ccSwitchPreparing"
          class="text-xs text-muted-foreground"
        >
          {{ t('ui.loadingImportSettings') }}
        </div>
      </div>

      <template #footer>
        <Button
          variant="outline"
          class="h-10 px-5"
          @click="showCcSwitchDialog = false"
        >
          {{ t('ui.close') }}
        </Button>
        <Button
          data-testid="ccswitch-confirm"
          class="h-10 px-5 shadow-lg shadow-primary/20"
          :disabled="ccSwitchConfirmDisabled"
          @click="confirmCcSwitchImport"
        >
          <Loader2
            v-if="ccSwitchLoading"
            class="animate-spin h-4 w-4 mr-2"
          />
          {{ ccSwitchLoading ? t('ui.preparing') : t('ui.importIntoCcSwitch') }}
        </Button>
      </template>
    </Dialog>

    <!-- 一键安装并配置 CLI 对话框 -->
    <ApiKeyInstallDialog
      v-model:open="showInstallDialog"
      :api-key="selectedInstallApiKey"
      :create-session="meApi.createApiKeyInstallSession"
    />

    <!-- 删除确认对话框 -->
    <AlertDialog
      v-model="showDeleteDialog"
      type="danger"
      :title="t('ui.confirmDeletion')"
      :description="t('ui.deleteKeyValueThisCannotBeUndone', { name: keyToDelete?.name ?? '' })"
      :confirm-text="t('ui.delete')"
      :loading="deleting"
      @confirm="deleteApiKey"
      @cancel="showDeleteDialog = false"
    />
  </div>
</template>

<script setup lang="ts">
import { ref, onMounted, computed, watch, reactive } from 'vue'
import { useI18n } from '@/i18n'
import { meApi, type ApiKey, type UserRoutingGroup } from '@/api/me'
import {
  Card,
  Button,
  Input,
  Label,
  Badge,
  Switch,
  Dialog,
  Pagination,
  RefreshButton,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui'
import { LoadingState, AlertDialog, EmptyState } from '@/components/common'
import ResponsiveTableLayout from '@/components/common/ResponsiveTableLayout.vue'
import { Plus, Key, Copy, Loader2, Activity, Download } from 'lucide-vue-next'
import { useToast } from '@/composables/useToast'
import { log } from '@/utils/logger'
import { parseApiError } from '@/utils/errorParser'
import { formatRateLimitSimple, formatDateOnly, formatNumber, formatTimeAgo } from '@/utils/format'
import { parseNumberInput } from '@/utils/form'
import { getErrorStatus } from '@/types/api-error'
import {
  hasChatPiiRedactionFeatureSettings,
  mergeChatPiiRedactionFeatureSettings,
  readChatPiiRedactionFeatureSettings,
} from '@/utils/featureSettings'
import {
  CC_SWITCH_TARGET_OPTIONS,
  buildCcSwitchProviderImportUrl,
  defaultCcSwitchProviderName,
  type CcSwitchModelIds,
  type CcSwitchTargetApp,
} from '@/features/api-keys/utils/ccswitchImport'
import { useClipboard } from '@/composables/useClipboard'
import { useClientPagination } from '@/composables/useClientPagination'
import ApiKeyInstallDialog from '@/features/api-keys/components/ApiKeyInstallDialog.vue'
import CreatedSecretDialog from '@/features/api-keys/components/CreatedSecretDialog.vue'
import KeyActionButtons from '@/features/api-keys/components/KeyActionButtons.vue'

const { t } = useI18n()
const { success, error: showError } = useToast()
const { copyToClipboard } = useClipboard()

const ccSwitchTargetOptions = CC_SWITCH_TARGET_OPTIONS
const DEFAULT_ROUTING_GROUP = '__follow_default__'
type CcSwitchModelFieldKey = keyof Required<CcSwitchModelIds>

interface KeyBadge {
  key: string
  variant: 'success' | 'secondary' | 'warning'
  label: string
}

function createEmptyKeyForm() {
  return {
    name: '',
    rateLimit: undefined as number | undefined,
    dailyUsageLimitUsd: undefined as number | undefined,
    concurrentLimit: undefined as number | undefined,
    ipRulesText: '',
    routingGroup: DEFAULT_ROUTING_GROUP,
    redactionMode: 'inherit' as 'inherit' | 'custom',
    redactionEnabled: false,
    redactionInjectNotice: true,
  }
}

const apiKeys = ref<ApiKey[]>([])
const loading = ref(false)
const creating = ref(false)
const deleting = ref(false)

const { currentPage, pageSize, pageItems: paginatedApiKeys } = useClientPagination(apiKeys, { pageSize: 10 })

const showCreateDialog = ref(false)
const showKeyDialog = ref(false)
const showDeleteDialog = ref(false)
const showInstallDialog = ref(false)
const showCcSwitchDialog = ref(false)

const keyForm = reactive(createEmptyKeyForm())
const routingGroups = ref<UserRoutingGroup[]>([])
const routingGroupsLoading = ref(false)
const routingGroupsError = ref('')
let routingGroupsRequest = 0

const newKeyValue = ref('')
const createdApiKey = ref<ApiKey | null>(null)
const keyToDelete = ref<ApiKey | null>(null)
const editingApiKey = ref<ApiKey | null>(null)
const selectedInstallApiKey = ref<ApiKey | null>(null)
const pendingFirstInstallApiKey = ref<ApiKey | null>(null)

const selectedCcSwitchApiKey = ref<ApiKey | null>(null)
const ccSwitchPlainApiKey = ref('')
const ccSwitchTargetApp = ref<CcSwitchTargetApp>('claude')
const ccSwitchProviderName = ref('')
const ccSwitchProviderNameDirty = ref(false)
const ccSwitchSiteName = ref('Aether Lite')
const ccSwitchModelIds = reactive<Record<CcSwitchModelFieldKey, string>>({
  default: '',
  haiku: '',
  sonnet: '',
  opus: '',
})
const ccSwitchBaseUrl = ref('')
const ccSwitchAvailableModels = ref<string[]>([])
const ccSwitchPreparing = ref(false)
const ccSwitchLoading = ref(false)

const unavailableRoutingGroup = computed(() => {
  const key = editingApiKey.value
  return key?.routing_group_id && !routingGroups.value.some(group => group.id === key.routing_group_id)
    ? { id: key.routing_group_id, name: apiKeyRoutingGroupName(key) }
    : null
})
const selectedRoutingGroupLabel = computed(() => {
  if (keyForm.routingGroup === DEFAULT_ROUTING_GROUP) return t('ui.useDefaulta44f9f9')
  const group = routingGroups.value.find(item => item.id === keyForm.routingGroup)
  return group ? group.name : unavailableRoutingGroup.value?.name ?? t('ui.selectedRoutingGroup')
})

const ccSwitchModelOptions = computed(() => ccSwitchAvailableModels.value)
const ccSwitchHasModelOptions = computed(() => ccSwitchModelOptions.value.length > 0)
const ccSwitchConfirmDisabled = computed(() =>
  ccSwitchLoading.value || ccSwitchPreparing.value || !ccSwitchHasModelOptions.value
)
const ccSwitchModelFields = computed<Array<{ key: CcSwitchModelFieldKey; label: string }>>(() =>
  ccSwitchTargetApp.value === 'claude'
    ? [
        { key: 'haiku', label: t('ui.haikuModelId') },
        { key: 'sonnet', label: t('ui.sonnetModelId') },
        { key: 'opus', label: t('ui.opusModelId') },
      ]
    : [{ key: 'default', label: t('ui.defaultModelId') }]
)
const ccSwitchModelHelpText = computed(() =>
  ccSwitchTargetApp.value === 'claude' ? t('ui.ccSwitchClaudeModelsHelp') : t('ui.ccSwitchGeneralModelsHelp')
)

onMounted(loadApiKeys)

watch(showKeyDialog, (isOpen) => {
  if (!isOpen && pendingFirstInstallApiKey.value) {
    closeCreatedKeyDialog()
  }
})

function resetKeyForm() {
  Object.assign(keyForm, createEmptyKeyForm())
}

function getKeyBadges(apiKey: ApiKey, includeDaily: boolean): KeyBadge[] {
  const badges: KeyBadge[] = [
    {
      key: 'status',
      variant: apiKey.is_active ? 'success' : 'secondary',
      label: apiKey.is_active ? t('ui.activee85e590') : t('ui.disable'),
    },
  ]
  if (apiKey.is_locked) {
    badges.push({ key: 'locked', variant: 'warning', label: t('ui.locked') })
  }
  badges.push(
    { key: 'rate', variant: 'secondary', label: formatRateLimitSimple(apiKey.rate_limit) },
    { key: 'concurrent', variant: 'secondary', label: formatConcurrentLimitSimple(apiKey.concurrent_limit) }
  )
  if (includeDaily && apiKey.daily_usage_limit_usd != null && apiKey.daily_usage_limit_usd > 0) {
    badges.push({ key: 'daily', variant: 'secondary', label: formatDailyUsageLimitSimple(apiKey.daily_usage_limit_usd) })
  }
  return badges
}

async function loadApiKeys() {
  loading.value = true
  try {
    apiKeys.value = await meApi.getApiKeys()
  } catch (error: unknown) {
    log.error('加载 API 密钥失败:', error)
    const status = getErrorStatus(error)
    if (status === undefined) {
      showError(t('ui.unableToConnectToTheServerCheckThatTheBackend'))
    } else if (status === 401) {
      showError(t('ui.authenticationFailedSignInAgain'))
    } else {
      showError(parseApiError(error, t('ui.failedToLoadApiKeys')))
    }
  } finally {
    loading.value = false
  }
}

function apiKeyRoutingGroupName(apiKey: ApiKey): string {
  return apiKey.routing_group_id ? apiKey.routing_group_name || t('ui.boundRoutingGroup') : t('ui.useDefaulta44f9f9')
}

async function loadRoutingGroups() {
  const request = ++routingGroupsRequest
  routingGroupsLoading.value = true
  routingGroupsError.value = ''
  try {
    const response = await meApi.getRoutingGroups()
    if (request === routingGroupsRequest) routingGroups.value = response.items
  } catch (error) {
    if (request === routingGroupsRequest) routingGroupsError.value = t('ui.failedToLoadRoutingGroups')
    log.error('加载用户策略分组失败:', error)
  } finally {
    if (request === routingGroupsRequest) routingGroupsLoading.value = false
  }
}

function openKeyDialog(apiKey: ApiKey | null) {
  editingApiKey.value = apiKey
  if (!apiKey) {
    createdApiKey.value = null
    resetKeyForm()
  } else {
    const redactionFeature = readChatPiiRedactionFeatureSettings(apiKey.feature_settings)
    Object.assign(keyForm, {
      name: apiKey.name || '',
      rateLimit: apiKey.rate_limit ?? undefined,
      dailyUsageLimitUsd: apiKey.daily_usage_limit_usd ?? undefined,
      concurrentLimit: apiKey.concurrent_limit ?? undefined,
      ipRulesText: apiKey.ip_rules?.join(', ') ?? '',
      routingGroup: apiKey.routing_group_id ?? DEFAULT_ROUTING_GROUP,
      redactionMode: hasChatPiiRedactionFeatureSettings(apiKey.feature_settings) ? 'custom' : 'inherit',
      redactionEnabled: redactionFeature.enabled,
      redactionInjectNotice: redactionFeature.inject_model_instruction,
    })
  }
  routingGroups.value = []
  void loadRoutingGroups()
  showCreateDialog.value = true
}

const openCreateApiKeyDialog = () => openKeyDialog(null)
const openEditApiKeyDialog = (apiKey: ApiKey) => openKeyDialog(apiKey)

function openInstallDialog(apiKey: ApiKey) {
  selectedInstallApiKey.value = apiKey
  showInstallDialog.value = true
}

function findModelBy(models: string[], predicate: (model: string) => boolean): string | undefined {
  return models.find(model => predicate(model.toLowerCase()))
}

function recommendedCcSwitchModelIds(targetApp: CcSwitchTargetApp, models: string[]): Record<CcSwitchModelFieldKey, string> {
  const isGpt = (m: string) => m.startsWith('gpt') || m.includes('gpt-')
  if (targetApp !== 'claude') {
    const picked = targetApp === 'gemini'
      ? findModelBy(models, m => m.includes('gemini'))
      : findModelBy(models, isGpt)
    return { default: picked || models[0] || '', haiku: '', sonnet: '', opus: '' }
  }
  const fallback = findModelBy(models, isGpt) || models[0] || ''
  const sonnet = findModelBy(models, m => m.includes('sonnet'))
    || findModelBy(models, m => m.includes('claude'))
    || fallback
  return {
    default: sonnet,
    haiku: findModelBy(models, m => m.includes('haiku')) || fallback,
    sonnet,
    opus: findModelBy(models, m => m.includes('opus')) || sonnet,
  }
}

function applyRecommendedCcSwitchModelIds(targetApp: CcSwitchTargetApp) {
  const recommended = recommendedCcSwitchModelIds(targetApp, ccSwitchAvailableModels.value)
  for (const field of ccSwitchModelFields.value) {
    ccSwitchModelIds[field.key] = recommended[field.key]
  }
}

function updateCcSwitchProviderName(value: string) {
  ccSwitchProviderName.value = value
  ccSwitchProviderNameDirty.value = true
}

function selectedCcSwitchModelIds(): CcSwitchModelIds {
  if (ccSwitchTargetApp.value === 'claude') {
    return {
      default: ccSwitchModelIds.sonnet.trim(),
      haiku: ccSwitchModelIds.haiku.trim(),
      sonnet: ccSwitchModelIds.sonnet.trim(),
      opus: ccSwitchModelIds.opus.trim(),
    }
  }
  return { default: ccSwitchModelIds.default.trim() }
}

async function prepareCcSwitchDialog() {
  ccSwitchPreparing.value = true
  try {
    const [clientConfig, modelsResponse] = await Promise.all([
      meApi.getClientConfig(),
      meApi.getAvailableModels({ limit: 1000 }),
    ])
    ccSwitchBaseUrl.value = clientConfig.base_url
    ccSwitchSiteName.value = clientConfig.site_name?.trim() || 'Aether Lite'
    if (!ccSwitchProviderNameDirty.value) {
      ccSwitchProviderName.value = defaultCcSwitchProviderName(ccSwitchSiteName.value)
    }
    const names = new Set<string>()
    for (const model of modelsResponse.models || []) {
      const name = String(model.name || '').trim()
      if (name) names.add(name)
    }
    ccSwitchAvailableModels.value = Array.from(names)
    applyRecommendedCcSwitchModelIds(ccSwitchTargetApp.value)
  } catch (error) {
    log.error('加载 CC Switch 导入配置失败:', error)
    showError(parseApiError(error, t('ui.failedToLoadCcSwitchImportSettings')))
  } finally {
    ccSwitchPreparing.value = false
  }
}

async function openCcSwitchImportDialog(apiKey: ApiKey, plainApiKey = '') {
  selectedCcSwitchApiKey.value = apiKey
  ccSwitchPlainApiKey.value = plainApiKey
  ccSwitchTargetApp.value = 'claude'
  ccSwitchProviderNameDirty.value = false
  ccSwitchProviderName.value = defaultCcSwitchProviderName(ccSwitchSiteName.value)
  ccSwitchBaseUrl.value = ''
  ccSwitchAvailableModels.value = []
  Object.assign(ccSwitchModelIds, { default: '', haiku: '', sonnet: '', opus: '' })
  showCcSwitchDialog.value = true
  await prepareCcSwitchDialog()
}

async function openCcSwitchImportDialogForCreatedKey() {
  if (!createdApiKey.value || !newKeyValue.value) return
  pendingFirstInstallApiKey.value = null
  showKeyDialog.value = false
  await openCcSwitchImportDialog(createdApiKey.value, newKeyValue.value)
}

function selectCcSwitchTarget(value: CcSwitchTargetApp) {
  ccSwitchTargetApp.value = value
  applyRecommendedCcSwitchModelIds(value)
}

async function confirmCcSwitchImport() {
  if (!selectedCcSwitchApiKey.value) return
  if (!ccSwitchHasModelOptions.value) {
    showError(t('ui.noModelsAvailableAskAnAdministratorToConfigureModelsBeforeb336abe'))
    return
  }
  const missingModelField = ccSwitchModelFields.value.find(field => !ccSwitchModelIds[field.key].trim())
  if (missingModelField) {
    showError(t('ui.pleaseFillInField', { label: missingModelField.label }))
    return
  }

  ccSwitchLoading.value = true
  try {
    const apiKey = ccSwitchPlainApiKey.value || (await meApi.getFullApiKey(selectedCcSwitchApiKey.value.id)).key
    const baseUrl = ccSwitchBaseUrl.value || (await meApi.getClientConfig()).base_url
    const importUrl = buildCcSwitchProviderImportUrl({
      targetApp: ccSwitchTargetApp.value,
      baseUrl,
      apiKey,
      apiKeyName: selectedCcSwitchApiKey.value.name,
      siteName: ccSwitchSiteName.value,
      modelIds: selectedCcSwitchModelIds(),
      providerName: ccSwitchProviderName.value,
    })
    if (importUrl.length > 8000) {
      showError(t('ui.theCcSwitchImportUrlIsTooLongSelectFewer'))
      return
    }
    window.location.href = importUrl
    success(t('ui.allowYourBrowserToOpenCcSwitchWhenPrompted'))
    showCcSwitchDialog.value = false
  } catch (error) {
    log.error('生成 CC Switch 导入链接失败:', error)
    const message = parseApiError(error, t('ui.failedToGenerateCcSwitchImportUrl'))
    const missingFullKey = message.includes('没有存储完整密钥信息') || message.includes('缺少完整密钥')
    showError(missingFullKey ? t('ui.theFullKeyIsUnavailableCreateANewApiKey') : message)
  } finally {
    ccSwitchLoading.value = false
  }
}

function closeCreatedKeyDialog() {
  showKeyDialog.value = false
  const pending = pendingFirstInstallApiKey.value
  pendingFirstInstallApiKey.value = null
  createdApiKey.value = null
  if (pending) void openInstallDialog(pending)
}

function closeApiKeyDialog() {
  ++routingGroupsRequest
  routingGroupsLoading.value = false
  showCreateDialog.value = false
  editingApiKey.value = null
  if (!showKeyDialog.value) createdApiKey.value = null
  resetKeyForm()
}

async function saveApiKey() {
  if (!keyForm.name.trim()) {
    showError(t('ui.enterAKeyName'))
    return
  }
  const routingGroupId = keyForm.routingGroup === DEFAULT_ROUTING_GROUP ? null : keyForm.routingGroup
  const routingGroupChanged = routingGroupId !== (editingApiKey.value?.routing_group_id ?? null)
  if (routingGroupChanged && routingGroupId && (
    routingGroupsLoading.value || routingGroupsError.value || !routingGroups.value.some(group => group.id === routingGroupId)
  )) {
    showError(t('ui.reloadAndSelectValidRoutingGroup'))
    return
  }

  creating.value = true
  try {
    const basePayload = {
      name: keyForm.name,
      rate_limit: keyForm.rateLimit ?? 0,
      daily_usage_limit_usd: keyForm.dailyUsageLimitUsd ?? 0,
      concurrent_limit: keyForm.concurrentLimit,
      ip_rules: parseIpRulesInput(keyForm.ipRulesText),
    }
    const redactionPayload = {
      enabled: keyForm.redactionEnabled,
      inject_model_instruction: keyForm.redactionInjectNotice,
    }
    if (editingApiKey.value) {
      await meApi.updateApiKey(editingApiKey.value.id, {
        ...basePayload,
        ...(routingGroupChanged ? { routing_group_id: routingGroupId } : {}),
        feature_settings: keyForm.redactionMode === 'custom'
          ? mergeChatPiiRedactionFeatureSettings(editingApiKey.value.feature_settings, redactionPayload)
          : null,
      })
      success(t('ui.apiKeyUpdated'))
    } else {
      const isCreatingFirstApiKey = apiKeys.value.length === 0
      const newKey = await meApi.createApiKey({
        ...basePayload,
        routing_group_id: routingGroupId,
        ...(keyForm.redactionMode === 'custom'
          ? { feature_settings: mergeChatPiiRedactionFeatureSettings(null, redactionPayload) }
          : {}),
      })
      newKeyValue.value = newKey.key || ''
      createdApiKey.value = newKey
      if (isCreatingFirstApiKey) pendingFirstInstallApiKey.value = newKey
      showKeyDialog.value = true
      success(t('ui.apiKeyCreated'))
    }
    closeApiKeyDialog()
    await loadApiKeys()
  } catch (error) {
    log.error(editingApiKey.value ? '更新 API 密钥失败:' : '创建 API 密钥失败:', error)
    showError(editingApiKey.value ? t('ui.failedToUpdateApiKey') : t('ui.failedToCreateApiKey'))
  } finally {
    creating.value = false
  }
}

function confirmDelete(apiKey: ApiKey) {
  keyToDelete.value = apiKey
  showDeleteDialog.value = true
}

async function deleteApiKey() {
  if (!keyToDelete.value) return
  deleting.value = true
  try {
    await meApi.deleteApiKey(keyToDelete.value.id)
    apiKeys.value = apiKeys.value.filter(k => k.id !== keyToDelete.value?.id)
    showDeleteDialog.value = false
    success(t('ui.apiKeyDeleted'))
  } catch (error) {
    log.error('删除 API 密钥失败:', error)
    showError(t('ui.failedToDeleteApiKey'))
  } finally {
    deleting.value = false
    keyToDelete.value = null
  }
}

async function toggleApiKey(apiKey: ApiKey) {
  try {
    const updated = await meApi.toggleApiKey(apiKey.id, !apiKey.is_active)
    const index = apiKeys.value.findIndex(k => k.id === apiKey.id)
    if (index !== -1) apiKeys.value[index].is_active = updated.is_active
    success(updated.is_active ? t('ui.keyEnabled') : t('ui.keyDisabled'))
  } catch (error) {
    log.error('切换密钥状态失败:', error)
    showError(t('ui.operationFailed'))
  }
}

async function copyApiKey(apiKey: ApiKey) {
  try {
    const response = await meApi.getFullApiKey(apiKey.id)
    if (await copyToClipboard(response.key, false)) {
      success(t('ui.fullKeyCopiedToClipboard'))
    }
  } catch (error) {
    log.error('复制密钥失败:', error)
    showError(t('ui.copyFailedPleaseTryAgain'))
  }
}

function formatConcurrentLimitSimple(concurrentLimit?: number | null): string {
  return concurrentLimit == null || concurrentLimit === 0
    ? t('ui.unlimitedConcurrency')
    : t('ui.concurrentLimitValue', { count: concurrentLimit })
}

function formatDailyUsageLimitSimple(limit?: number | null): string {
  return limit == null || limit === 0
    ? t('ui.noDailyLimit')
    : t('ui.usdPerDayValue', { amount: limit.toFixed(2) })
}

function formatIpRules(ipRules?: string[] | null): string {
  return ipRules && ipRules.length > 0 ? ipRules.join(', ') : t('ui.noRestriction')
}

function parseIpRulesInput(value: string): string[] | null {
  const items = value.split(',').map(item => item.trim()).filter(Boolean)
  return items.length > 0 ? items : null
}
</script>

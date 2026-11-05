<script setup lang="ts">
import { useI18n } from '@/i18n'
const { t } = useI18n()

import { ref } from 'vue'
import {
  Code,
  Server,
  Key,
  Container,
  Shield,
  Monitor,
  Check,
  Copy,
  Zap,
} from 'lucide-vue-next'
import { panelClasses } from './guide-config'
import { useClipboard } from '@/composables/useClipboard'

// 部署步骤数据
const activeDeployTab = ref(0)
const copiedStep = ref<string | null>(null)

const productionSteps = [
  {
    title: '克隆代码',
    code: 'git clone --branch master --single-branch https://github.com/YorhaL/Aether-Lite.git\ncd Aether-Lite',
    icon: Code
  },
  {
    get title() { return t('ui.configureEnvironmentVariables') },
    note: '生成密钥并填入 .env',
    code: 'cp .env.example .env\n./generate_keys.sh',
    icon: Key
  },
  {
    get title() { return t('ui.deployUpdate') },
    note: '自动执行数据库迁移',
    code: 'docker compose pull && docker compose up -d',
    icon: Container
  },
  {
    get title() { return t('ui.backupBeforeUpgrade') },
    note: '可选',
    code: 'docker compose exec postgres pg_dump -U postgres aether | gzip > backup_$(date +%Y%m%d_%H%M%S).sql.gz',
    icon: Shield,
    optional: true
  }
]

const developmentSteps = [
  {
    get title() { return t('ui.startDependencies') },
    note: '可选，make dev 会自动启动',
    code: 'docker compose up -d postgres redis',
    icon: Container
  },
  {
    get title() { return t('ui.installFrontendDependencies') },
    note: '首次本地开发',
    code: '(cd frontend && npm install)',
    icon: Server
  },
  {
    get title() { return t('ui.startDevelopmentServices') },
    note: '后端 + Vite dev server',
    code: 'make dev',
    icon: Monitor
  }
]

const { copyToClipboard } = useClipboard()

async function copyStep(stepId: string, code: string) {
  if (!(await copyToClipboard(code, false))) return
  copiedStep.value = stepId
  setTimeout(() => {
    copiedStep.value = null
  }, 2000)
}

</script>

<template>
  <div class="space-y-12">
    <!-- Hero 区域 -->
    <div class="space-y-4">
      <div class="inline-flex items-center gap-1.5 rounded-full bg-[#cc785c]/10 dark:bg-[#cc785c]/20 border border-[#cc785c]/20 dark:border-[#cc785c]/40 px-3 py-1 text-xs font-medium text-[#cc785c] dark:text-[#d4a27f]">
        <Zap class="h-3 w-3" /> {{ t('lite.textcdcd66bc') }}
      </div>
      <h1 class="text-3xl font-bold text-[#262624] dark:text-[#f1ead8]">
        {{ t('guide.nav.overview') }}
      </h1>
      <p class="text-base text-[#666663] dark:text-[#a3a094] max-w-2xl">
        {{ t('lite.text81a15f19') }}
      </p>
    </div>

    <!-- 1. 项目部署 -->
    <section
      id="production"
      class="scroll-mt-24 lg:scroll-mt-20"
    >
      <h2>{{ t('ui.1Deployment') }}</h2>

      <div
        :class="[panelClasses.card]"
        class="mt-6"
      >
        <!-- Tab 切换 -->
        <div class="flex max-w-full overflow-x-auto border-b border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] px-5">
          <button
            v-for="(tab, idx) in [
              { icon: Container, label: 'Docker 预构建镜像' },
              { icon: Monitor, label: '本地开发' }
            ]"
            :key="idx"
            class="flex shrink-0 items-center gap-2 px-4 py-3 text-sm font-medium whitespace-nowrap transition-colors border-b-2 -mb-px hover:text-[#262624] dark:hover:text-[#f1ead8]"
            :class="activeDeployTab === idx
              ? 'border-[#cc785c] text-[#cc785c] dark:text-[#d4a27f]'
              : 'border-transparent text-[#666663] dark:text-[#a3a094]'"
            @click="activeDeployTab = idx"
          >
            <component
              :is="tab.icon"
              class="h-4 w-4 shrink-0"
            />
            {{ tab.label }}
          </button>
        </div>

        <!-- 生产环境步骤 -->
        <div
          v-show="activeDeployTab === 0"
          class="p-5 space-y-3"
        >
          <div
            v-for="(step, idx) in productionSteps"
            :key="idx"
            class="group rounded-xl border border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] overflow-hidden transition-colors"
            :class="step.optional ? 'border-dashed opacity-80' : ''"
          >
            <div class="flex items-center gap-3 px-4 py-3">
              <span class="w-6 h-6 rounded-full flex items-center justify-center text-xs font-bold flex-shrink-0 bg-[#cc785c] text-white">
                {{ idx + 1 }}
              </span>
              <div class="flex-1 min-w-0">
                <div class="flex items-center gap-2">
                  <span class="text-sm font-medium text-[#262624] dark:text-[#f1ead8]">{{ step.title }}</span>
                  <span
                    v-if="step.optional"
                    class="text-[10px] px-1.5 py-0.5 rounded-full bg-[#e5e4df] dark:bg-[rgba(227,224,211,0.12)] text-[#666663] dark:text-[#a3a094]"
                  > {{ t('ui.optional') }} </span>
                </div>
                <span
                  v-if="step.note"
                  class="text-xs text-[#91918d] dark:text-[#a3a094]/80"
                >{{ step.note }}</span>
              </div>
              <button
                class="flex items-center gap-1.5 px-2.5 py-1 rounded-md text-xs text-[#666663] dark:text-[#a3a094] hover:bg-[#f0f0eb] dark:hover:bg-[#3a3731] transition-colors shrink-0"
                @click="copyStep(`prod-${idx}`, step.code)"
              >
                <Check
                  v-if="copiedStep === `prod-${idx}`"
                  class="h-3.5 w-3.5 text-green-500"
                />
                <Copy
                  v-else
                  class="h-3.5 w-3.5"
                />
                {{ copiedStep === `prod-${idx}` ? t('common.copied') : t('common.copy') }}
              </button>
            </div>
            <pre class="px-4 pb-3 text-[13px] font-mono text-[#262624] dark:text-[#f1ead8] overflow-x-auto leading-relaxed border-t border-[#e5e4df]/50 dark:border-[rgba(227,224,211,0.06)] pt-3 mx-4 mb-1"><code>{{ step.code }}</code></pre>
          </div>
        </div>

        <!-- 开发环境步骤 -->
        <div
          v-show="activeDeployTab === 1"
          class="p-5 space-y-3"
        >
          <div
            v-for="(step, idx) in developmentSteps"
            :key="idx"
            class="group rounded-xl border border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] overflow-hidden transition-colors"
          >
            <div class="flex items-center gap-3 px-4 py-3">
              <span class="w-6 h-6 rounded-full flex items-center justify-center text-xs font-bold flex-shrink-0 bg-[#cc785c] text-white">
                {{ idx + 1 }}
              </span>
              <div class="flex-1 min-w-0">
                <div class="flex items-center gap-2">
                  <span class="text-sm font-medium text-[#262624] dark:text-[#f1ead8]">{{ step.title }}</span>
                </div>
                <span
                  v-if="step.note"
                  class="text-xs text-[#91918d] dark:text-[#a3a094]/80"
                >{{ step.note }}</span>
              </div>
              <button
                class="flex items-center gap-1.5 px-2.5 py-1 rounded-md text-xs text-[#666663] dark:text-[#a3a094] hover:bg-[#f0f0eb] dark:hover:bg-[#3a3731] transition-colors shrink-0"
                @click="copyStep(`dev-${idx}`, step.code)"
              >
                <Check
                  v-if="copiedStep === `dev-${idx}`"
                  class="h-3.5 w-3.5 text-green-500"
                />
                <Copy
                  v-else
                  class="h-3.5 w-3.5"
                />
                {{ copiedStep === `dev-${idx}` ? t('common.copied') : t('common.copy') }}
              </button>
            </div>
            <pre class="px-4 pb-3 text-[13px] font-mono text-[#262624] dark:text-[#f1ead8] overflow-x-auto leading-relaxed border-t border-[#e5e4df]/50 dark:border-[rgba(227,224,211,0.06)] pt-3 mx-4 mb-1"><code>{{ step.code }}</code></pre>
          </div>
        </div>
      </div>
    </section>

    <!-- 2. 配置流程 -->
    <section
      id="config-steps"
      class="scroll-mt-24 lg:scroll-mt-20"
    >
      <h2>{{ t('ui.2ConfigurationWorkflow') }}</h2>

      <div class="space-y-8 mt-6">
        <div>
          <h3>{{ t('ui.1CreateAUnifiedModel') }}</h3>
          <p>{{ t('ui.usingOpus46AsAnExampleAddOtherModels') }}</p>
          <img
            loading="lazy"
            src="/guide/quickstart-create-model.webp"
            :alt="t('guide.nav.concepts.createModel')"
            class="rounded-xl border border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] shadow-sm mt-4 w-full"
          >
        </div>

        <div>
          <h3> {{ t('lite.textc80c14f3') }} </h3>
          <p> {{ t('lite.text891e93f5') }} </p>
          <img
            loading="lazy"
            src="/guide/quickstart-add-provider.webp"
            :alt="t('guide.nav.concepts.addProvider')"
            class="rounded-xl border border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] shadow-sm mt-4 w-full"
          >
        </div>

        <div>
          <h3>{{ t('ui.3AddAnEndpoint') }}</h3>
          <div class="grid grid-cols-1 md:grid-cols-2 gap-4 mt-4">
            <img
              loading="lazy"
              src="/guide/quickstart-add-endpoint-1.webp"
              :alt="t('ui.addAnEndpointStep1')"
              class="rounded-xl border border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] shadow-sm w-full"
            >
            <img
              loading="lazy"
              src="/guide/quickstart-add-endpoint-2.webp"
              :alt="t('ui.addAnEndpointStep2')"
              class="rounded-xl border border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] shadow-sm w-full"
            >
          </div>
        </div>

        <div>
          <h3>{{ t('ui.4AddAnApiKey') }}</h3>
          <img
            loading="lazy"
            src="/guide/quickstart-add-key.webp"
            :alt="t('guide.nav.concepts.addKey')"
            class="rounded-xl border border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] shadow-sm mt-4 w-full"
          >
        </div>

        <div>
          <h3>{{ t('ui.5LinkAGlobalModel') }}</h3>
          <div class="grid grid-cols-1 md:grid-cols-2 gap-4 mt-4">
            <img
              loading="lazy"
              src="/guide/quickstart-link-model-1.webp"
              :alt="t('ui.linkAGlobalModelStep1')"
              class="rounded-xl border border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] shadow-sm w-full"
            >
            <img
              loading="lazy"
              src="/guide/quickstart-link-model-2.webp"
              :alt="t('ui.linkAGlobalModelStep2')"
              class="rounded-xl border border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] shadow-sm w-full"
            >
          </div>
        </div>

        <div>
          <h3>{{ t('ui.6ModelMapping') }}</h3>
          <img
            loading="lazy"
            src="/guide/quickstart-model-mapping.webp"
            :alt="t('guide.nav.concepts.modelMapping')"
            class="rounded-xl border border-[#e5e4df] dark:border-[rgba(227,224,211,0.12)] shadow-sm mt-4 w-full"
          >
        </div>
      </div>
    </section>

    <!-- 3. 异步任务 -->
    <section
      id="async-tasks"
      class="scroll-mt-24 lg:scroll-mt-20"
    >
      <h2> {{ t('lite.text719b1e68') }} </h2>
      <p> {{ t('lite.text1bf3acd7') }} </p>

      <ul class="list-decimal pl-5 mt-4 text-[#666663] dark:text-[#a3a094] space-y-1">
        <li><span class="font-medium text-[#262624] dark:text-[#f1ead8]">Veo</span></li>
        <li><span class="font-medium text-[#262624] dark:text-[#f1ead8]">Sora</span></li>
      </ul>
    </section>
  </div>
</template>

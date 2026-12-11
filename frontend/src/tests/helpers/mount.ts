import { afterEach } from 'vitest'
import { createApp, h, nextTick, type App, type Component, type ComponentPublicInstance, type Plugin } from 'vue'
import { createPinia, disposePinia, type Pinia } from 'pinia'
import { createI18n } from '@/i18n'

interface MountedEntry {
  app: App
  root: HTMLElement
  pinia?: Pinia
}

const mountedEntries: MountedEntry[] = []

afterEach(() => {
  cleanupMounted()
})

export function cleanupMounted(): void {
  for (const { app, root, pinia } of mountedEntries.splice(0)) {
    app.unmount()
    if (pinia) disposePinia(pinia)
    root.remove()
  }
}

export interface MountOptions {
  props?: Record<string, unknown>
  slots?: Record<string, () => unknown>
  plugins?: Plugin[]
  withI18n?: boolean
  withPinia?: boolean
  attachToBody?: boolean
  beforeMount?: (ctx: { app: App; pinia?: Pinia }) => void
}

export function mountComponent(
  component: Component,
  options: MountOptions = {},
): { app: App; root: HTMLElement; pinia?: Pinia; vm: ComponentPublicInstance } {
  const {
    props,
    slots,
    plugins = [],
    withI18n = false,
    withPinia = false,
    attachToBody = true,
    beforeMount,
  } = options

  const root = document.createElement('div')
  if (attachToBody) document.body.appendChild(root)

  const app = slots
    ? createApp({ render: () => h(component, props, slots) })
    : createApp(component, props)

  let pinia: Pinia | undefined
  if (withPinia) {
    pinia = createPinia()
    app.use(pinia)
  }
  if (withI18n) {
    app.use(createI18n())
  }
  for (const plugin of plugins) {
    app.use(plugin)
  }

  beforeMount?.({ app, pinia })
  const vm = app.mount(root)
  const entry: MountedEntry = { app, root, pinia }
  mountedEntries.push(entry)
  return { ...entry, vm }
}

export async function flushPromises(ticks = 4): Promise<void> {
  for (let i = 0; i < ticks; i++) {
    await Promise.resolve()
    await nextTick()
  }
}

export async function settleDom(ticks = 6): Promise<void> {
  await flushPromises(ticks)
  await new Promise(resolve => setTimeout(resolve, 0))
  await nextTick()
}

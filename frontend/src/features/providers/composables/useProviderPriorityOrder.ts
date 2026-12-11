import { computed, nextTick, onScopeDispose, ref, watch, type Ref } from 'vue'
import { useEventListener, useRafFn } from '@vueuse/core'
import { useI18n } from '@/i18n'

interface PointerDrag { providerId: string; pointerId: number; startX: number; startY: number; handle: HTMLElement; scroller: HTMLElement | null }

/** Pointer + keyboard reordering of `[data-provider-sort-id]` items inside `container`. */
export function useProviderPriorityOrder<P extends { id: string; name: string }>(
  providers: () => P[],
  container: Ref<HTMLElement | null>,
  options: { disabled: () => boolean; move: (providerId: string, targetId: string) => void },
) {
  const { t } = useI18n()
  const draggingId = ref<string | null>(null)
  const dropTargetId = ref<string | null>(null)
  const pointer = ref({ x: 0, y: 0 })
  const announcement = ref('')
  let drag: PointerDrag | null = null
  let suppressClickUntil = 0

  const orderedProviders = computed(providers)
  const has = (id: string | undefined) => orderedProviders.value.some(provider => provider.id === id)
  const draggingProvider = computed(() => orderedProviders.value.find(provider => provider.id === draggingId.value))
  const dragPreviewStyle = computed(() => ({
    left: `${Math.max(8, Math.min(pointer.value.x + 12, window.innerWidth - 208))}px`,
    top: `${Math.max(8, Math.min(pointer.value.y + 12, window.innerHeight - 48))}px`,
  }))

  function move(providerId: string, targetId: string) {
    if (options.disabled()) return
    options.move(providerId, targetId)
    announcement.value = t('ui.schedulingOrderUpdatedChangesTakeEffectAfterSaving')
  }

  function updateDropTarget() {
    const target = document.elementFromPoint(pointer.value.x, pointer.value.y)?.closest<HTMLElement>('[data-provider-sort-id]')
    const id = target?.dataset.providerSortId
    dropTargetId.value = target && container.value?.contains(target) && id !== draggingId.value && has(id) ? id ?? null : null
  }

  function scrollParent(element: HTMLElement): HTMLElement | null {
    for (let node = element.parentElement; node && node !== document.body; node = node.parentElement) {
      if (/(auto|scroll)/.test(getComputedStyle(node).overflowY) && node.scrollHeight > node.clientHeight) return node
    }
    return document.scrollingElement as HTMLElement | null
  }

  // Auto-scroll the nearest scroll container while the pointer hovers its top/bottom edge.
  const { pause, resume } = useRafFn(() => {
    const scroller = drag?.scroller
    if (scroller) {
      const isDocument = scroller === document.scrollingElement
      const bounds = scroller.getBoundingClientRect()
      const top = isDocument ? 0 : Math.max(0, bounds.top)
      const bottom = isDocument ? window.innerHeight : Math.min(window.innerHeight, bounds.bottom)
      const { x, y } = pointer.value
      if (isDocument || (x >= bounds.left && x <= bounds.right)) {
        if (y < top + 48) scroller.scrollTop -= Math.min(12, (top + 48 - y) / 4)
        else if (y > bottom - 48) scroller.scrollTop += Math.min(12, (y - bottom + 48) / 4)
      }
    }
    updateDropTarget()
  }, { immediate: false })

  function cancelDrag() {
    const previous = drag
    drag = null
    pause()
    if (draggingId.value) suppressClickUntil = Date.now() + 250
    draggingId.value = null
    dropTargetId.value = null
    if (previous?.handle.hasPointerCapture?.(previous.pointerId)) previous.handle.releasePointerCapture(previous.pointerId)
  }

  function startDrag(providerId: string, event: PointerEvent) {
    const handle = event.currentTarget
    if (options.disabled() || event.button !== 0 || event.isPrimary === false || orderedProviders.value.length < 2
      || !has(providerId) || !(handle instanceof HTMLElement)) return
    cancelDrag()
    event.preventDefault()
    handle.focus({ preventScroll: true })
    drag = { providerId, pointerId: event.pointerId, startX: event.clientX, startY: event.clientY, handle, scroller: scrollParent(handle) }
    pointer.value = { x: event.clientX, y: event.clientY }
    handle.setPointerCapture?.(event.pointerId)
  }

  function handleSortKeydown(providerId: string, event: KeyboardEvent) {
    if (event.key === 'Escape') return cancelDrag()
    const direction = ({ ArrowUp: -1, ArrowLeft: -1, ArrowDown: 1, ArrowRight: 1 } as Record<string, number>)[event.key]
    if (direction === undefined || drag) return
    event.preventDefault()
    const index = orderedProviders.value.findIndex(provider => provider.id === providerId)
    const target = orderedProviders.value[index + direction]
    if (index < 0 || !target) return
    const handle = event.currentTarget as HTMLElement
    move(providerId, target.id)
    void nextTick(() => handle.focus({ preventScroll: true }))
  }

  /** Capture-phase click guard so the click that ends a drag never opens a row. */
  function handleSortClick(event: MouseEvent) {
    if (!draggingId.value && Date.now() >= suppressClickUntil) return
    suppressClickUntil = 0
    event.preventDefault()
    event.stopPropagation()
  }

  const sortItemClass = (providerId: string) => ({
    'opacity-40': draggingId.value === providerId,
    'ring-2 ring-inset ring-primary/60 bg-primary/5': dropTargetId.value === providerId,
  })

  const ownsPointer = (event: PointerEvent) => drag?.pointerId === event.pointerId
  useEventListener(window, 'pointermove', (event: PointerEvent) => {
    if (!drag || !ownsPointer(event)) return
    pointer.value = { x: event.clientX, y: event.clientY }
    if (!draggingId.value) {
      if (Math.hypot(event.clientX - drag.startX, event.clientY - drag.startY) < 5) return
      draggingId.value = drag.providerId
      resume()
    }
    event.preventDefault()
    updateDropTarget()
  }, { passive: false })
  useEventListener(window, 'pointerup', (event: PointerEvent) => {
    if (!ownsPointer(event)) return
    const providerId = draggingId.value
    if (providerId) {
      pointer.value = { x: event.clientX, y: event.clientY }
      updateDropTarget()
    }
    const targetId = dropTargetId.value
    cancelDrag()
    if (providerId && targetId) move(providerId, targetId)
  })
  for (const type of ['pointercancel', 'lostpointercapture'] as const) {
    useEventListener(window, type, (event: PointerEvent) => { if (ownsPointer(event)) cancelDrag() })
  }
  useEventListener(window, 'blur', cancelDrag)
  useEventListener(window, 'keydown', (event: KeyboardEvent) => { if (event.key === 'Escape') cancelDrag() })
  watch(() => providers().map(provider => provider.id), cancelDrag, { immediate: true })
  onScopeDispose(cancelDrag)

  return { orderedProviders, draggingProvider, dragPreviewStyle, announcement, startDrag, cancelDrag, handleSortKeydown, handleSortClick, sortItemClass }
}

import { afterEach, describe, expect, it, vi } from 'vitest'
import { h, nextTick, ref } from 'vue'
import { mountComponent } from '@/tests/helpers/mount'
import ProviderPriorityInput from '../ProviderPriorityInput.vue'

const LABEL = 'Provider One 的组内优先级'

function mountInput() {
  const state = { priority: ref(10), disabled: ref(false), editContext: ref('group-one:all-models') }
  const changed = vi.fn((value: number) => { state.priority.value = value })
  const rowEvents = { onClick: vi.fn(), onMousedown: vi.fn(), onPointerdown: vi.fn(), onKeydown: vi.fn() }
  const { root } = mountComponent({
    render: () => h('div', rowEvents, [h(ProviderPriorityInput, {
      providerName: 'Provider One', priority: state.priority.value, disabled: state.disabled.value,
      editContext: state.editContext.value, 'onUpdate:priority': changed,
    })]),
  })
  return {
    ...state, changed, rowEvents,
    button: () => root.querySelector<HTMLButtonElement>(`button[aria-label="${LABEL}"]`),
    input: () => root.querySelector<HTMLInputElement>(`input[aria-label="${LABEL}"]`),
  }
}

async function edit(control: ReturnType<typeof mountInput>, value = '24') {
  control.button()!.click()
  await nextTick()
  const input = control.input()!
  input.value = value
  input.dispatchEvent(new Event('input', { bubbles: true }))
  return input
}

const key = (target: Element, name: string) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true }))
const blur = (target: Element) => target.dispatchEvent(new Event('blur', { bubbles: true }))

afterEach(() => { vi.restoreAllMocks() })

describe('ProviderPriorityInput', () => {
  it('shows only a number button until clicked, then focuses and selects the saved value', async () => {
    const select = vi.spyOn(HTMLInputElement.prototype, 'select')
    const control = mountInput()
    expect(control.input()).toBeNull()
    expect(control.button()?.textContent?.trim()).toBe('10')
    control.button()!.click()
    await nextTick()
    expect(document.activeElement).toBe(control.input())
    expect(control.input()?.value).toBe('10')
    expect(select).toHaveBeenCalledOnce()
  })

  it.each([0, 24, 2147483647])('submits valid priority %i once on blur', async (priority) => {
    const control = mountInput()
    blur(await edit(control, String(priority)))
    await nextTick()
    expect(control.changed).toHaveBeenCalledExactlyOnceWith(priority)
    expect(control.button()?.textContent?.trim()).toBe(String(priority))
  })

  it.each(['', '-1', '1.5', '2147483648'])('restores the saved priority for invalid input %j', async (value) => {
    const control = mountInput()
    blur(await edit(control, value))
    await nextTick()
    expect(control.changed).not.toHaveBeenCalled()
    expect(control.input()).toBeNull()
    expect(control.button()?.textContent?.trim()).toBe('10')
  })

  it.each([['Enter', [24]], ['Escape', []]] as const)('%s closes the editor, ignores a trailing blur and restores button focus', async (name, calls) => {
    const control = mountInput()
    const input = await edit(control)
    key(input, name)
    await nextTick()
    blur(input)
    await nextTick()
    expect(control.changed.mock.calls).toEqual(calls.map(value => [value]))
    expect(control.input()).toBeNull()
    expect(control.button()?.textContent?.trim()).toBe(String(calls[0] ?? 10))
    expect(document.activeElement).toBe(control.button())
  })

  it.each(['priority', 'disabled', 'editContext'] as const)('discards unfinished drafts when %s changes', async (prop) => {
    const control = mountInput()
    const oldInput = await edit(control)
    if (prop === 'priority') control.priority.value = 99
    else if (prop === 'disabled') control.disabled.value = true
    else control.editContext.value = 'group-two:claude-sonnet'
    await nextTick()
    expect(control.input()).toBeNull()
    blur(oldInput)
    key(oldInput, 'Enter')
    expect(control.changed).not.toHaveBeenCalled()
    expect(control.button()?.textContent?.trim()).toBe(prop === 'priority' ? '99' : '10')
    expect(control.button()?.disabled).toBe(prop === 'disabled')
  })

  it('stops row click, drag-starting pointer events, and keyboard shortcuts in both states', async () => {
    const control = mountInput()
    const fire = (target: Element) => {
      for (const type of ['mousedown', 'pointerdown']) target.dispatchEvent(new MouseEvent(type, { bubbles: true }))
      key(target, 'ArrowUp')
    }
    fire(control.button()!)
    const input = await edit(control)
    input.click()
    fire(input)
    for (const listener of Object.values(control.rowEvents)) expect(listener).not.toHaveBeenCalled()
  })
})

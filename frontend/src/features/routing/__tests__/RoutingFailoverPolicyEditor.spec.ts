import { describe, expect, it } from 'vitest'
import { h, nextTick, ref } from 'vue'
import { mountComponent } from '@/tests/helpers/mount'
import RoutingFailoverPolicyEditor from '../components/RoutingFailoverPolicyEditor.vue'
import { normalizeRoutingFailoverPolicy, type RoutingFailoverPolicy } from '../utils/routingPolicy'

const SUCCESS = '成功转移规则'
const STOP = '错误终止规则'

function mountEditor() {
  const policy = ref(normalizeRoutingFailoverPolicy())
  const editor = ref<{ commitJsonDrafts: () => boolean } | null>(null)
  const pending = ref(false)
  const disabled = ref(false)
  const { root } = mountComponent({
    setup: () => () => h(RoutingFailoverPolicyEditor, {
      ref: editor,
      disabled: disabled.value,
      modelValue: policy.value,
      'onUpdate:modelValue': (value: RoutingFailoverPolicy) => { policy.value = value },
      onPendingChange: (value: boolean) => { pending.value = value },
    }),
  })
  const control = <T extends HTMLElement>(label: string): T => {
    const element = root.querySelector<T>(`[aria-label="${label}"]`)
    if (!element) throw new Error(`Missing control: ${label}`)
    return element
  }
  const click = async (label: string) => { control<HTMLButtonElement>(label).click(); await nextTick() }
  const type = async (label: string, value: string) => {
    const field = control<HTMLInputElement>(label)
    field.value = value
    field.dispatchEvent(new Event('input', { bubbles: true }))
    await nextTick()
  }
  const editJson = async (section: string, value: string) => {
    if (!root.querySelector(`[aria-label="${section} JSON"]`)) await click(`切到${section} JSON`)
    await type(`${section} JSON`, value)
  }
  const commit = () => editor.value!.commitJsonDrafts()
  const rules = () => policy.value.failover_rules
  const alert = () => root.querySelector('[role="alert"]')?.textContent ?? null
  return { root, policy, pending, disabled, control, click, type, editJson, commit, rules, alert }
}

describe('RoutingFailoverPolicyEditor', () => {
  it.each(['{}', '{"success_failover_pattern":[]}', '{"failover_rules":{"error_stop_patterns":[]}}'])('rejects missing JSON sections instead of clearing rules: %s', async draft => {
    const view = mountEditor()
    view.policy.value.failover_rules.success_failover_patterns = [{ pattern: 'capacity', status_codes: [] }]
    await nextTick()
    await view.editJson(SUCCESS, draft)
    expect(view.commit()).toBe(false)
    expect(view.rules().success_failover_patterns).toEqual([{ pattern: 'capacity', status_codes: [] }])
  })

  it.each([
    ['[{"pattern":"capacity"}]', true],
    ['{"failover_rules":{"success_failover_patterns":[{"pattern":"capacity"}]}}', true],
    ['[{"pattern":"capacity","status_codes":[500]}]', false],
    ['[{"pattern":1}]', false],
    ['["x"]', false],
  ])('parses success JSON %s', async (draft, valid) => {
    const view = mountEditor()
    await view.editJson(SUCCESS, draft)
    expect(view.commit()).toBe(valid)
    if (valid) expect(view.rules().success_failover_patterns).toEqual([{ pattern: 'capacity', status_codes: [] }])
  })

  it('commits both JSON sections atomically, never applying a partial draft', async () => {
    const view = mountEditor()
    await view.editJson(SUCCESS, '[{"pattern":"(?i)capacity"}]')
    expect(view.pending.value).toBe(true)
    await view.editJson(STOP, '{')
    expect(view.commit()).toBe(false)
    expect(view.rules().success_failover_patterns).toEqual([])
    await view.editJson(STOP, '[{"status_codes":[400,413,400]}]')
    expect(view.commit()).toBe(true)
    await nextTick()
    expect(view.rules()).toEqual({
      success_failover_patterns: [{ pattern: '(?i)capacity', status_codes: [] }],
      error_stop_patterns: [{ pattern: '', status_codes: [400, 413] }],
    })
    expect(view.pending.value).toBe(false)
    expect(view.alert()).toBeNull()
  })

  it('applies JSON when returning to the form and keeps invalid JSON visible until corrected', async () => {
    const view = mountEditor()
    await view.editJson(STOP, '{')
    await view.click(`切回${STOP}表单`)
    expect(view.alert()).toContain('JSON')
    await view.editJson(STOP, '[{"status_codes":[429,500],"pattern":"rate"}]')
    await view.click(`格式化${STOP} JSON`)
    expect(view.control<HTMLTextAreaElement>(`${STOP} JSON`).value).toContain('\n')
    await view.click(`切回${STOP}表单`)
    expect(view.rules().error_stop_patterns).toEqual([{ pattern: 'rate', status_codes: [429, 500] }])
    expect(view.control<HTMLInputElement>('终止规则 1 状态码').value).toBe('429, 500')
  })

  it('disables every control and refuses to commit while a save is in flight', async () => {
    const view = mountEditor()
    await view.editJson(SUCCESS, '[{"pattern":"capacity"}]')
    view.disabled.value = true
    await nextTick()
    for (const button of view.root.querySelectorAll<HTMLButtonElement>('button')) expect(button.disabled).toBe(true)
    expect(view.commit()).toBe(false)
    expect(view.rules().success_failover_patterns).toEqual([])
  })

  it('preserves status-code typing, keeps drafts attached after deletion, and rejects invalid input on commit', async () => {
    const view = mountEditor()
    await view.click(`添加${STOP}`)
    const statuses = view.control<HTMLInputElement>('终止规则 1 状态码')
    for (const value of ['4', '400,', '400, ', '400, 41', '400，413']) {
      await view.type('终止规则 1 状态码', value)
      expect(statuses.value).toBe(value)
    }
    expect(view.rules().error_stop_patterns[0].status_codes).toEqual([400, 413])
    await view.click(`添加${STOP}`)
    await view.type('终止规则 2 状态码', '429, 503')
    await view.click(`删除${STOP} 1`)
    expect(view.control<HTMLInputElement>('终止规则 1 状态码').value).toBe('429, 503')
    expect(view.commit()).toBe(true)
    expect(view.rules().error_stop_patterns).toEqual([{ pattern: '', status_codes: [429, 503] }])
    await view.type('终止规则 1 状态码', 'oops')
    expect(view.alert()).toContain('400–599')
    expect(view.commit()).toBe(false)
  })

  it('edits budgets and regex rules and reports incomplete rules', async () => {
    const view = mountEditor()
    await view.type('全局最大转移次数', '4')
    await view.type('全局最大转移时间', '15')
    expect(view.policy.value).toMatchObject({ max_transfer_count: 4, max_transfer_timeout_seconds: 15 })
    await view.click(`添加${SUCCESS}`)
    expect(view.alert()).toContain('正则表达式')
    await view.type(`${SUCCESS} 1 正则`, '(?i)capacity.*exhausted')
    expect(view.rules().success_failover_patterns[0].pattern).toBe('(?i)capacity.*exhausted')
    expect(view.alert()).toBeNull()
    await view.click(`删除${SUCCESS} 1`)
    expect(view.rules().success_failover_patterns).toHaveLength(0)
    view.policy.value = { ...view.policy.value, max_transfer_count: Number.NaN }
    await nextTick()
    expect(view.commit()).toBe(false)
  })
})

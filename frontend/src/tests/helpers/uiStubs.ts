/* eslint-disable vue/one-component-per-file */
import { defineComponent, h, type Component } from 'vue'

export function passthroughStub(tag = 'div', name?: string): Component {
  return defineComponent({
    name,
    inheritAttrs: false,
    setup(_, { attrs, slots }) {
      return () => h(tag, attrs, slots.default?.())
    },
  })
}

export const EmptyStub = defineComponent({
  name: 'EmptyStub',
  setup: () => () => null,
})

export const ButtonStub = defineComponent({
  name: 'ButtonStub',
  inheritAttrs: false,
  props: {
    disabled: { type: Boolean, default: false },
    type: { type: String, default: 'button' },
  },
  emits: ['click'],
  setup(props, { attrs, emit, slots }) {
    return () => h('button', {
      ...attrs,
      type: props.type,
      disabled: props.disabled,
      onClick: (event: MouseEvent) => emit('click', event),
    }, slots.default?.())
  },
})

export const InputStub = defineComponent({
  name: 'InputStub',
  inheritAttrs: false,
  props: {
    modelValue: { type: [String, Number], default: '' },
    disabled: { type: Boolean, default: false },
    type: { type: String, default: 'text' },
    id: { type: String, default: undefined },
  },
  emits: ['update:modelValue'],
  setup(props, { attrs, emit }) {
    return () => {
      const { size: _size, ...rest } = attrs
      void _size
      return h('input', {
        ...rest,
        id: props.id,
        type: props.type,
        disabled: props.disabled,
        value: props.modelValue ?? '',
        onInput: (event: Event) => emit('update:modelValue', (event.target as HTMLInputElement).value),
      })
    }
  },
})

export const TextareaStub = defineComponent({
  name: 'TextareaStub',
  inheritAttrs: false,
  props: {
    modelValue: { type: String, default: '' },
    disabled: { type: Boolean, default: false },
  },
  emits: ['update:modelValue'],
  setup(props, { attrs, emit }) {
    return () => h('textarea', {
      ...attrs,
      value: props.modelValue ?? '',
      disabled: props.disabled,
      onInput: (event: Event) => emit('update:modelValue', (event.target as HTMLTextAreaElement).value),
    })
  },
})

export const SwitchStub = defineComponent({
  name: 'SwitchStub',
  inheritAttrs: false,
  props: {
    modelValue: { type: Boolean, default: false },
    checked: { type: Boolean, default: undefined },
    disabled: { type: Boolean, default: false },
  },
  emits: ['update:modelValue', 'update:checked'],
  setup(props, { attrs, emit }) {
    return () => {
      const value = props.checked ?? props.modelValue
      return h('button', {
        ...attrs,
        type: 'button',
        role: 'switch',
        disabled: props.disabled,
        'aria-checked': String(value),
        'aria-pressed': value,
        onClick: () => {
          emit('update:modelValue', !value)
          emit('update:checked', !value)
        },
      })
    }
  },
})

export const CheckboxStub = defineComponent({
  name: 'CheckboxStub',
  inheritAttrs: false,
  props: {
    modelValue: { type: Boolean, default: false },
    checked: { type: Boolean, default: undefined },
    disabled: { type: Boolean, default: false },
  },
  emits: ['update:modelValue', 'update:checked'],
  setup(props, { attrs, emit }) {
    return () => {
      const value = props.checked ?? props.modelValue
      return h('input', {
        ...attrs,
        type: 'checkbox',
        checked: value,
        disabled: props.disabled,
        onChange: (event: Event) => {
          const next = (event.target as HTMLInputElement).checked
          emit('update:modelValue', next)
          emit('update:checked', next)
        },
      })
    }
  },
})

export const SelectStub = defineComponent({
  name: 'SelectStub',
  inheritAttrs: false,
  props: {
    modelValue: { type: [String, Number], default: '' },
    disabled: { type: Boolean, default: false },
  },
  emits: ['update:modelValue'],
  setup(props, { attrs, emit, slots }) {
    return () => h('select', {
      ...attrs,
      value: props.modelValue ?? '',
      disabled: props.disabled,
      onChange: (event: Event) => emit('update:modelValue', (event.target as HTMLSelectElement).value),
    }, slots.default?.())
  },
})

export const SelectItemStub = defineComponent({
  name: 'SelectItemStub',
  inheritAttrs: false,
  props: {
    value: { type: [String, Number], required: true },
    disabled: { type: Boolean, default: false },
  },
  setup(props, { attrs, slots }) {
    return () => h('option', { ...attrs, value: props.value, disabled: props.disabled }, slots.default?.())
  },
})

export const DialogStub = defineComponent({
  name: 'DialogStub',
  inheritAttrs: false,
  props: {
    open: { type: Boolean, default: undefined },
    modelValue: { type: Boolean, default: undefined },
  },
  emits: ['update:open', 'update:modelValue'],
  setup(props, { attrs, slots }) {
    return () => {
      const isOpen = props.open ?? props.modelValue ?? true
      return isOpen
        ? h('div', { role: 'dialog', 'data-testid': 'dialog', ...attrs }, [slots.header?.(), slots.default?.(), slots.footer?.()])
        : null
    }
  },
})

export const LabelStub = passthroughStub('label', 'LabelStub')

export function slotPassthroughStub(tag = 'div', name?: string): Component {
  return defineComponent({
    name,
    inheritAttrs: false,
    setup(_, { attrs, slots }) {
      return () => h(tag, attrs, [
        slots.header?.(),
        slots.default?.(),
        slots.actions?.(),
        slots.pagination?.(),
        slots.filter?.({ close: () => undefined }),
        slots.footer?.(),
      ])
    },
  })
}

export function createUiStubs(overrides: Record<string, unknown> = {}) {
  const div = passthroughStub('div')
  const span = passthroughStub('span')
  const multiSlotDiv = slotPassthroughStub('div')
  return {
    Card: passthroughStub('section', 'CardStub'),
    Separator: passthroughStub('hr', 'SeparatorStub'),
    Tabs: div,
    TabsList: div,
    TabsTrigger: ButtonStub,
    TabsContent: div,
    Button: ButtonStub,
    Input: InputStub,
    Textarea: TextareaStub,
    Label: LabelStub,
    Checkbox: CheckboxStub,
    Switch: SwitchStub,
    Select: SelectStub,
    SelectTrigger: EmptyStub,
    SelectValue: EmptyStub,
    SelectContent: passthroughStub('optgroup', 'SelectContentStub'),
    SelectItem: SelectItemStub,
    Badge: passthroughStub('span', 'BadgeStub'),
    Skeleton: passthroughStub('div', 'SkeletonStub'),
    Drawer: DialogStub,
    Dialog: DialogStub,
    DialogContent: div,
    DialogHeader: div,
    DialogTitle: passthroughStub('h2', 'DialogTitleStub'),
    DialogDescription: passthroughStub('p', 'DialogDescriptionStub'),
    DialogFooter: div,
    Table: passthroughStub('table', 'TableStub'),
    TableHeader: passthroughStub('thead', 'TableHeaderStub'),
    TableBody: passthroughStub('tbody', 'TableBodyStub'),
    TableRow: passthroughStub('tr', 'TableRowStub'),
    TableHead: passthroughStub('th', 'TableHeadStub'),
    TableCell: passthroughStub('td', 'TableCellStub'),
    TableCard: slotPassthroughStub('section', 'TableCardStub'),
    SortableTableHead: slotPassthroughStub('th', 'SortableTableHeadStub'),
    TableFilterMenu: multiSlotDiv,
    Avatar: span,
    AvatarFallback: span,
    Pagination: div,
    RefreshButton: ButtonStub,
    Tooltip: div,
    TooltipProvider: div,
    TooltipTrigger: div,
    TooltipContent: EmptyStub,
    Collapsible: div,
    CollapsibleTrigger: ButtonStub,
    CollapsibleContent: div,
    DropdownMenu: div,
    DropdownMenuTrigger: div,
    DropdownMenuContent: div,
    DropdownMenuItem: ButtonStub,
    Popover: div,
    PopoverTrigger: div,
    PopoverContent: div,
    ...overrides,
  }
}

export function createIconStubs(names: readonly string[]): Record<string, Component> {
  const stub = passthroughStub('span', 'IconStub')
  return Object.fromEntries(names.map(name => [name, stub]))
}

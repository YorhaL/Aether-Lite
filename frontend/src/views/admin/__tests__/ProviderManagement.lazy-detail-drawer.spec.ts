import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { expect, it } from 'vitest'

it('keeps the heavy provider detail drawer out of the initial route chunk', () => {
  const source = readFileSync(resolve(process.cwd(), 'src/views/admin/ProviderManagement.vue'), 'utf8')
  expect(source).not.toMatch(/import ProviderDetailDrawer from/)
  expect(source).toContain("import('@/features/providers/components/ProviderDetailDrawer.vue')")
})

import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'

const source = readFileSync(
  resolve(process.cwd(), 'src/features/providers/components/ProviderDetailDrawer.vue'),
  'utf8',
)

describe('ProviderDetailDrawer loading priorities', () => {
  it('plays the drawer transition when the lazily mounted component first appears', () => {
    const drawerTemplate = source
      .split('<Transition')[1]
      ?.split('>')[0]

    expect(drawerTemplate).toBeTruthy()
    expect(drawerTemplate).toContain('appear')
    expect(source).toContain('absolute inset-0 bg-black/30')
  })

  it('loads provider detail resources together', () => {
    expect(source).toContain('await Promise.all([loadProvider(), loadEndpoints(), loadProviderKeysPage(), loadModels(), loadMappingPreview()])')
  })

  it('keeps model and mapping loading states independent', () => {
    expect(source).toContain(':loading="loadingProviderModels"')
    expect(source).toContain(':loading="loadingProviderMappingPreview"')
    expect(source).not.toContain(':loading="loadingProviderModels || loadingProviderKeys"')
    expect(source).not.toContain(':loading="loadingProviderEndpoints || loadingProviderKeys || loadingProviderModels || loadingProviderMappingPreview"')
  })

  it('shows the provider-wide key total in the paginated footer', () => {
    expect(source).toContain("{{ t('ui.total76e547a') }} {{ providerKeysTotal }}")
    expect(source).not.toContain("{{ t('ui.total76e547a') }} {{ allKeys.length }}")
  })

  it('does not mount closed child dialogs or blur the page behind the drawer', () => {
    expect(source).not.toContain('backdrop-blur-sm')
    expect(source).toContain('v-if="provider && open && endpointDialogOpen"')
    expect(source).toContain('v-if="open && keyFormDialogOpen"')
    expect(source).not.toContain('oauthAccountDialogOpen')
    expect(source).not.toContain('oauthKeyEditDialogOpen')
    expect(source).toContain('v-if="open && keyPermissionsDialogOpen"')
    expect(source).toContain('v-if="open && modelFormDialogOpen && provider"')
    expect(source).toContain('v-if="open && batchAssignDialogOpen && provider"')
    expect(source).toContain('v-if="open && failoverRulesDialogOpen"')
  })

  it('marks a transport-error stop policy as a configured failover rule', () => {
    expect(source).toContain('Object.values(rules).some')
  })

  it('guards against stale provider switches, handles model load errors, and propagates model refreshes', () => {
    expect(source).toContain('let drawerLoadRequestId = 0')
    expect(source).toContain('let modelsLoadRequestId = 0')
    expect(source).toContain('@refresh="handleDataChanged"')
    expect(source).not.toContain('@refresh="loadAllProviderData"')
    expect(source).toContain('providerModels.value = []')
  })
})

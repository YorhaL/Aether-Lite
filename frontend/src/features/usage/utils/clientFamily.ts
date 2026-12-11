const CLIENT_FAMILY_LABELS = new Map(Object.entries({
  codex: 'Codex',
  codex_vscode: 'Codex VS Code',
  claude_code: 'Claude Code',
  opencode: 'OpenCode',
  gemini_cli: 'Gemini CLI',
  openai_js_sdk: 'OpenAI JS SDK',
  openai_python_sdk: 'OpenAI Python SDK',
  anthropic_js_sdk: 'Anthropic JS SDK',
  anthropic_python_sdk: 'Anthropic Python SDK',
  qwen_code: 'Qwen Code',
  roo_code: 'Roo Code',
  kilocode: 'KiloCode',
  cherrystudio: 'Cherry Studio',
  openui: 'OpenUI',
  cursor: 'Cursor',
  windsurf: 'Windsurf',
  continue: 'Continue',
  cline: 'Cline',
  aider: 'Aider',
  langchain: 'LangChain',
  llamaindex: 'LlamaIndex',
  sdk: 'SDK',
  generic: 'generic',
}))

export function formatClientFamily(value: string | null | undefined): string {
  return CLIENT_FAMILY_LABELS.get(value?.trim().toLowerCase() ?? '') ?? 'unknown'
}

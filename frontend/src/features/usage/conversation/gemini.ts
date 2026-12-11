import { responsesItem } from './openai'
import { array, base64Image, formatJson, message, str, text, toolResult, toolUse, type FormatParser, type Raw, type RenderBlock } from './types'

const candidateParts = (body: Raw) => array((array(body.candidates)[0]?.content as Raw | undefined)?.parts)

function part(part: Raw): RenderBlock | null {
  const call = part?.functionCall as Raw | undefined
  if (part?.text !== undefined) return text(String(part.text))
  if (part?.inlineData) return base64Image((part.inlineData as Raw).data, (part.inlineData as Raw).mimeType)
  if (call) return toolUse(str(call.name) || '函数调用', call.args ?? {})
  if (part?.functionResponse) return toolResult(formatJson((part.functionResponse as Raw).response))
  return null
}

const parts = (list: Raw[]) => list.map(part).filter(block => block !== null)

export const gemini: FormatParser = {
  name: 'gemini',
  modelHints: ['gemini'],
  assistantLabel: 'Model',
  toolLabels: ['函数调用', '函数结果'],
  detect(request, response) {
    if (Array.isArray(request?.contents)) return 90
    return response?.candidates ? 85 : 0
  },
  request(body) {
    const instruction = (body.system_instruction || body.systemInstruction) as Raw | undefined
    return {
      system: Array.isArray(instruction?.parts)
        ? array(instruction.parts).filter(p => typeof p.text === 'string').map(p => p.text).join('\n')
        : undefined,
      messages: array(body.contents).filter(Boolean).map(content => (
        message(content.role === 'model' ? 'assistant' : 'user', parts(array(content.parts)))
      )),
    }
  },
  response(body) {
    const content = parts(candidateParts(body))
    if (content.length) return { messages: [message('assistant', content)] }
    return { messages: array(body.output).filter(item => item?.type === 'message').map(item => responsesItem(item, 'assistant')) }
  },
  stream(chunks) {
    let content = ''
    const calls: RenderBlock[] = []
    for (const p of chunks.flatMap(candidateParts)) {
      const call = p?.functionCall as Raw | undefined
      if (typeof p?.text === 'string') content += p.text
      else if (call) calls.push(toolUse(str(call.name) || '函数调用', call.args ?? {}))
    }
    return { messages: [message('assistant', content ? [text(content), ...calls] : calls)] }
  },
}

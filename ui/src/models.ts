/** 按用户自定义顺序排列模型：已排序项在前，未排序项按字典序跟随。 */
export function sortModels(models: string[], order: string[]): string[] {
  const set = new Set(models)
  const front = order.filter((m) => set.has(m))
  const rest = models.filter((m) => !front.includes(m)).sort((a, b) => a.localeCompare(b))
  return [...front, ...rest]
}

/** 在排序列表中上移 / 下移一项，返回新的顺序数组。 */
export function moveModel(order: string[], model: string, delta: number): string[] {
  const idx = order.indexOf(model)
  const next = idx + delta
  if (idx < 0 || next < 0 || next >= order.length) return order
  const out = order.slice()
  const [m] = out.splice(idx, 1)
  out.splice(next, 0, m)
  return out
}

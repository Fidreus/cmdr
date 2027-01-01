/**
 * Violations of every type-aware rule, keyed by rule name, for `../../type-aware-rules.test.js`. The rule
 * must report each line marked `// !`. Extend a seed when a rule misses something it should catch.
 */
export const seeds = {
  'await-thenable': `export async function f() {
  await 5 // !
}
export async function g(xs: number[]) {
  for await (const x of xs) console.log(x) // !
}`,
  'no-array-delete': `export const f = (xs: number[]) => {
  delete xs[0] // !
}`,
  'no-base-to-string': `class A { x = 1 }
export const s = String(new A()) // !
export const t = 'v' + { a: 1 }.toString() // !`,
  'no-confusing-void-expression': `export const f = () => console.log('x') // !
export const g = [1].map(() => { return console.log('x') }) // !`,
  'no-deprecated': `/** @deprecated use other */
const old = () => 1
export const x = old() // !
export const y = document.execCommand('copy') // !`,
  'no-duplicate-type-constituents': `export type T = 'a' | 'b' | 'a' // !
export const f = (x?: string | undefined) => x // !`,
  'no-floating-promises': `const p = async () => { await Promise.resolve() }
export const f = () => {
  p() // !
  p().then(() => 1) // !
  void p()
}`,
  'no-for-in-array': `export const f = (xs: string[]) => {
  for (const i in xs) console.log(i) // !
}`,
  'no-generated-empty-object-type': `export type T = Omit<{ a: 1 }, 'a'> // !
export type U = Pick<{ a: 1 }, never> // !`,
  'no-implied-eval': `export const f = () => {
  setTimeout('alert(1)', 10) // !
  return new Function('return 1') // !
}`,
  'no-meaningless-void-operator': `const f = () => {}
export const g = () => {
  void f() // !
}`,
  'no-misused-promises': `const p = async () => Promise.resolve(true)
export const f = () => {
  if (p()) return 1 // !
  ;[1].forEach(async () => { await p() }) // !
  return 2
}
export const o: { cb: () => void } = {
  cb: async () => { await p() }, // !
}`,
  'no-misused-spread': `export const a = { ...[1, 2] } // !
export const b = { ...Promise.resolve({ x: 1 }) } // !
export const c = [...'abc'] // !`,
  'no-mixed-enums': `export enum E {
  A = 1,
  B = 'b', // !
}`,
  'no-redundant-type-constituents': `export type T = unknown | string // !
export type U = 'a' | string // !`,
  'no-unnecessary-boolean-literal-compare': `export const f = (x: boolean) => {
  if (x === true) return 1 // !
  return 2
}`,
  'no-unnecessary-condition': `export const f = (x: string, y: { a: number }) => {
  if (y) return 1 // !
  return x ?? 'z' // !
}
export const g = (x: { a: number }) => x?.a // !
export const h = (kind: 'a' | 'b') => {
  if (kind === 'a') return 1
  if (kind === 'b') return 2 // !
  return 3
}
export const w = () => {
  while (true) { if (Math.random() > 0.5) break }
}`,
  'no-unnecessary-template-expression': `const s: string = 'x'
export const t = \`\${s}\` // !
export const u = \`a\${'b'}\` // !`,
  'no-unnecessary-type-arguments': `const f = <T = number>(x?: T) => x
export const y = f<number>() // !`,
  'no-unnecessary-type-assertion': `const x: string = 'a'
export const y = x as string // !
export const z = x! // !`,
  'no-unnecessary-type-conversion': `const x: string = 'a'
export const y = String(x) // !
export const z = !!(x === 'a') // !`,
  'no-unnecessary-type-parameters': `export function f<T>(x: T): void { // !
  console.log(x)
}`,
  'no-unsafe-argument': `const f = (x: string) => x
export const y = (v: any) => f(v) // !`,
  'no-unsafe-assignment': `export const f = (v: any) => {
  const x = v // !
  const y: string = JSON.parse('1') // !
  const [z] = v as any[] // !
  return [typeof x, y, typeof z].length
}`,
  'no-unsafe-call': `export const f = (v: any) => {
  v() // !
  new v() // !
}`,
  'no-unsafe-class-instance-assignment': `class A {
  x = 1
}
export const a: A = { x: 1 } // !
export const f = (b: { x: number }): A => b // !`,
  'no-unsafe-enum-comparison': `enum E { A = 1 }
export const f = (x: E) => x === 1 // !`,
  'no-unsafe-member-access': `export const f = (v: any) => typeof v.a // !`,
  'no-unsafe-return': `export const f = (v: any): string => v // !
export const g = (v: any) => {
  return v // !
}`,
  'no-unsafe-unary-minus': `export const f = (x: string) => -x // !`,
  'no-useless-default-assignment': `export const f = ({ a = 1 }: { a: number }) => a // !`,
  'no-unused-destructure-type-properties': `export const f = ({ a }: { a: string; b: string }) => a // !`,
  'only-throw-error': `export const f = () => {
  throw 'x' // !
}
export const g = (e: { a: 1 }) => {
  throw e // !
}`,
  'prefer-promise-reject-errors': `export const f = () => Promise.reject('x') // !
export const g = () => new Promise<void>((_, reject) => { reject(5) }) // !`,
  'prefer-reduce-type-parameter': `export const f = (xs: number[]) => xs.reduce((a, x) => a.concat(x), [] as number[]) // !`,
  'prefer-return-this-type': `export class A {
  f(): A { // !
    return this
  }
}`,
  'related-getter-setter-pairs': `export class A {
  private v = '1'
  get x(): string { // !
    return this.v
  }
  set x(v: number) {
    this.v = v.toFixed()
  }
}`,
  'require-await': `export const f = async () => 1 // !
export async function g() { // !
  return 2
}
export const h = async () => Promise.resolve(1)`,
  'restrict-comparison-operands': `export const f = (a: { x: number }, b: { x: number }) => a < b // !`,
  'restrict-plus-operands': `export const f = (a: string, b: number) => a + b // !
export const g = (a: string, b: boolean) => a + b // !`,
  'restrict-template-expressions': `export const f = (n: number, b: boolean, u: string | undefined, o: { a: 1 }) => [
  \`\${n}\`, // !
  \`\${b}\`, // !
  \`\${u}\`, // !
  \`\${o}\`, // !
]`,
  'return-await': `const p = async () => Promise.resolve(1)
export async function f() {
  try {
    return p() // !
  } catch {
    return 2
  }
}
export async function g() {
  return p()
}`,
  'unbound-method': `class A {
  m() {
    return this
  }
}
const a = new A()
export const f = a.m // !
export const { m } = a // !`,
  'use-unknown-in-catch-callback-variable': `export const f = (p: Promise<number>) => p.catch((e: any) => 1) // !
export const g = (p: Promise<number>) => p.catch((e: Error) => e.name) // !`,
}

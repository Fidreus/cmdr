import { describe, it, expect } from 'vitest'
import { destinationStages, nextDestinationSelection, type DestinationText } from './destination-selection'

const file = (value: string): DestinationText => ({ value, lastNameIs: 'file', flavor: 'posix' })
const selected = (text: DestinationText): string[] =>
  destinationStages(text).map((stage) => text.value.slice(stage.start, stage.end))

describe('destinationStages', () => {
  it('steps through the path, the bare name, and the name', () => {
    expect(selected(file('/a/b/report.pdf'))).toEqual(['/a/b/report.pdf', 'report', 'report.pdf'])
  })

  it('takes a compound extension as one', () => {
    expect(selected(file('/a/w.tar.gz'))).toEqual(['/a/w.tar.gz', 'w', 'w.tar.gz'])
  })

  it('has two stages for a name with no extension, a dotfile, or a folder', () => {
    expect(selected(file('/a/README'))).toEqual(['/a/README', 'README'])
    expect(selected(file('/a/.zshrc'))).toEqual(['/a/.zshrc', '.zshrc'])
    expect(selected({ ...file('/a/photos.2024'), lastNameIs: 'directory' })).toEqual(['/a/photos.2024', 'photos.2024'])
  })

  it('never splits the folder several items land in', () => {
    expect(selected({ ...file('/a/Tool.app'), lastNameIs: 'targetFolder' })).toEqual(['/a/Tool.app', 'Tool.app'])
  })

  it('skips a trailing slash, and reads the name before it as a folder', () => {
    expect(selected(file('/a/v1.2/'))).toEqual(['/a/v1.2/', 'v1.2'])
  })

  it('drops the repeat when the box holds only a name', () => {
    expect(selected(file('report.pdf'))).toEqual(['report.pdf', 'report'])
  })

  it('has only the whole text at a root, and nothing for an empty box', () => {
    expect(selected(file('/'))).toEqual(['/'])
    expect(selected(file(''))).toEqual([])
    expect(selected({ ...file('C:\\'), flavor: 'windows' })).toEqual(['C:\\'])
    expect(selected({ ...file('\\\\nas\\share'), flavor: 'windows' })).toEqual(['\\\\nas\\share'])
  })

  it('separates at a typed backslash on Windows only', () => {
    const typed = 'C:\\Users\\report.pdf'
    expect(selected({ ...file(typed), flavor: 'windows' })).toEqual([typed, 'report', 'report.pdf'])
    expect(selected(file('/a/x\\y.pdf'))).toEqual(['/a/x\\y.pdf', 'x\\y', 'x\\y.pdf'])
  })
})

describe('nextDestinationSelection', () => {
  const text = file('/a/report.pdf')

  it('goes round', () => {
    expect(nextDestinationSelection(text, { start: 0, end: 13 })).toEqual({ start: 3, end: 9 })
    expect(nextDestinationSelection(text, { start: 3, end: 9 })).toEqual({ start: 3, end: 13 })
    expect(nextDestinationSelection(text, { start: 3, end: 13 })).toEqual({ start: 0, end: 13 })
  })

  it('goes to the bare name from any other selection', () => {
    expect(nextDestinationSelection(text, { start: 5, end: 5 })).toEqual({ start: 3, end: 9 })
    expect(nextDestinationSelection(file('foo'), { start: 1, end: 1 })).toEqual({ start: 0, end: 3 })
  })
})

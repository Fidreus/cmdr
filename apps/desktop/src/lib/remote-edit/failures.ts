/** The two typed refusals of the remote-edit commands, carried from the IPC call to the words (`edit-words.ts`). */
import type { PutBackRefusal, RemoteEditActionError } from '#lib/ipc/bindings.js'
import { TypedFailure, failureOf } from '#lib/ipc/typed-failure.js'

export class RemoteEditActionFailure extends TypedFailure<RemoteEditActionError> {
  constructor(failure: RemoteEditActionError) {
    super(failure, `remote edit action refused: ${failure.type}`)
    this.name = 'RemoteEditActionFailure'
  }
}

export class PutBackFailure extends TypedFailure<PutBackRefusal> {
  constructor(failure: PutBackRefusal) {
    super(failure, `put back refused: ${failure.type}`)
    this.name = 'PutBackFailure'
  }
}

export function throwActionFailure(failure: RemoteEditActionError): never {
  throw new RemoteEditActionFailure(failure)
}

export function throwPutBackFailure(failure: PutBackRefusal): never {
  throw new PutBackFailure(failure)
}

export function asActionFailure(error: unknown): RemoteEditActionError | null {
  return failureOf(RemoteEditActionFailure, error)
}

export function asPutBackFailure(error: unknown): PutBackRefusal | null {
  return failureOf(PutBackFailure, error)
}

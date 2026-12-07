# pt decisions

The non-obvious why behind `terms.json` rulings. Voice: `style.md`; open questions: `review-queue.md`.

## The bare `pt` pile is European (`settings.archives.compressionLevel.description`, `fileOperations.transferDialog.compressLevelCaption`)

- Mining `_ignored/i18n/pt/` once shipped `ficheiros`. Recheck rulings citing it.

## Apagar, never Excluir (`fileOperations.delete.*`, `commands.fileDelete*`, `ai.local.delete*`, `settings.mediaIndex.*`, `transfer.delete`)

- Finder pt-BR has zero `Excluir`, data included (`Apagar modelo de IA?`). The noun `apagamento` keeps `exclusão` out.

## `drive` is always `disco` (`errors.listing.*`, `errors.provider.pCloudFuse.*`, `fileExplorer.unreachable.*`)

- Finder says `Discos externos`; its `unidade` is only the physical mechanism.

## Parent folder (`commands.navParent.label`, `settings.behavior.doubleClickPane*`, `fileExplorer.doubleClickHint.body`)

- `pasta superior` over the pile's `pasta pai`: a switch is a whole-catalog migration or nothing (review queue).
  `pasta principal` means something else.

## Go to folder (`menu.go.goToPath`, `commands.navGoToPath.label`, `goToPath.dialog.*`)

- `Ir para pasta` (Finder N83) for menu and title alike, though Finder's dialog says `Ir Para a Pasta`: one command, one
  name.

## Archives (`settings.archives.*`, `fileExplorer.archiveEnterMenu.*`, `fileExplorer.readOnly.*`, `fileOperations.archivePassword.*`)

- A double `arquivo` (file + `arquivo compactado`) reads fine. `pathErrorNotZip` says `nome do arquivo compactado` so it
  doesn't ask for a filename. Browse → `Navegar`, beside `Abrir`. `settings.archives.ooxml.*` keeps bare `pacotes` so
  the row stays wider than the bundles card.

## Settings sections and transfer dialog (`settings.section.*`, `fileOperations.transferDialog.*`, `fileOperations.transferProgress.stall*`)

- `sourceGroupTitle`/`targetGroupTitle` → `De` / `Para` (TC, DC); `origem` / `destino` stay for the controls.
- `Sem progresso há {duration}`. `parou de avançar` over `travou` (a crash) or bare `parou` (ended).
  `O arquivo de registro` keeps the log file apart from the `registro de operações` feature.

## Operation queue (`queue.*`, `commands.queueShow.*`, `fileOperations.transferProgress.queue*`)

- `Fila de operações` because the queue also holds deletes, renames, and creations. Shares its head noun with
  `Registro de operações`: rename both or neither.

## Queue chip, dismiss, and failure notices (`queue.row.dismiss*`, `queue.failureToast.*`, `queue.chip.*`)

- `Dispensar` over `Ignorar` (this catalog's Skip) and `Descartar`.
- `Não foi possível concluir` + action noun (Finder); in `failureToast.summary` it sits OUTSIDE the plural so only the
  noun branches. `queue.chip.ariaLabel` spells `por cento`.

## Background button (`fileOperations.transferProgress.background*`)

- `Em segundo plano` reads as a command; bare `Segundo plano` would title a section. Never `2º plano`.

## Quit gate (`main.quit.*`)

- `Continuar trabalhando` over `Cancelar` (would cancel the operations) and any postpone phrase.
- `em andamento` (Finder) over `em execução`. `é interrompido onde está` over `para onde está`, which garden-paths.

## Operation log (`operationLog.*`, `commands.logOperationLog.*`)

- `Revertida` (the operation) vs `Revertido` (an item) agree with different subjects; never unify. Status words copy
  `queue.row.status`.

## Rollback confirm and finish (`fileOperations.rollbackConfirm.*`, `operationLog.dialog.rollBackRest`, `queue.row.statusAwaitingAnswer`)

- `Precisa de resposta` over `Aguardando resposta`, which echoes the `queued` arm.
- `Manter os arquivos` over `Mantê-los`: the prior sentence names REPLACED files. `Concluir a reversão`; `Para concluir`
  reads as "in conclusion". `percorrer`, since `revisar` is Review.

## Rollback outcome notice (`fileOperations.cancelRollback.*`, `fileOperations.cancelRollback.stagedLeftover.*`, `fileOperations.leftovers.*`)

- Reason lines: `{name} ficou como está: <motivo>.`; `mudou depois que o Cmdr colocou lá`: the null object dodges a
  gendered clitic. The three put-back verbs (`style.md`) beat the `@key` asking for one.
- `na próxima vez que se conectar lá`, never a time. `stagingFolderKept` guards the USER's files: never suggest deleting
  the folder. `no lugar` means "instead" here.

## Rename and create refusals (`errors.mutation.*`, `errors.volume.*`, `fileExplorer.rename.*`, `fileOperations.newEntry.*`, `fileOperations.validation.nameNotUsable`)

- `deviceSessionReset` isn't a disconnect: never `desconecte`; `perdeu a referência`, never `perdeu o controle`.
  `O macOS se recusou a mover` over `não permitiu` (reads as permissions). `a alteração` (the request) vs `as mudanças`
  (in the file system).
- Still-running toasts take the act as subject (`A criação de “X”`): X may be a folder. `nameNotUsable` has no final
  period, as it's composed into `{reason}`. `e outros {N} itens`, Finder's order (`MR201_V3`).

## Eject and disconnect refusals (`errors.eject.*`)

- Each value follows a colon in the eject/disconnect toast: a full, capitalized sentence. Either may concern a share or
  a phone: `<sujeito> ainda está usando algo lá. <ação>, depois tente de novo.`, never `este disco` or `ejete-o`.
- `{app}` opens bare (`mds_stores` isn't an app). Eject all → `Ejetar tudo` (Finder `N199.1`).

## Trash buttons and refusals (`fileOperations.trash.*`, `commands.fileGoToTrash.*`, `errors.write.trashRefused.*`, `fileOperations.delete.cloudOnlineOnly*`)

- `trashRefused`: a bare `# itens` (no article: all or some) with `ficou` / `ficaram` inside each branch, over
  `# dos itens`, which reads as "only some". Never suggest retrying. `Desfazer mover para o Lixo` in command and menu
  (Finder `ME14`).
- Online-only delete keeps four facts: the Trash would download first, so only deleting the WHOLE selection is offered,
  no copy stays in the Trash (don't soften it), and the ways out.

## Crash dialog (`crashReporter.dialog.*`, `settings.updates.crashReports.*`)

- `continuou funcionando` over `continuou rodando`, which echoes `rodando em segundo plano`. `unknown` says neither
  `encerrou` nor `continuou`.

## Report notes (`errorReporter.amend*`, `errorReporter.autoSentToast.*`)

- `nota` over MS `observação`: the two dialogs share one box. View buttons → `Ver X` (`Visualizar` is the menu).

## Selection dialog (`selection.*`, `menu.select.*`, `commands.selectionSelectSameKind.*`, `menu.context.selection`)

- `Desmarcar` (Finder), never pt-PT `Desselecionar`, identical on every surface. Hints start with the button's exact
  text. kind → `Tipo` (Finder).

## One thing, one name (`queryUi.*`, `viewer.search.*`, `viewer.saveAs.*`)

- Reset → `Restaurar` (Finder), `redefinir` only for zoom.
- Agreement isn't drift: keep `Ambos` / `Ambas`. `Em execução` (a server) vs `Em andamento` (a task); `memória` (RAM) vs
  `anotações` (Ask Cmdr's memory). ❌ Never sweep `de novo` → `novamente`.
- `viewer.saveAs.defaultName` is `selecao` without the cedilla: a default filename.

## Native menus (`menu.*`, `licensing.windowTitle.*`, `main.instanceLock.*`)

- Cut → `Cortar` in `menu.edit.cut` (Finder's menu bar), `Recortar` elsewhere (MS, Finder `QK5`); review queue.
  `Remover` a tag: it deletes nothing.

## Dock icon menu (`menu.dock.*`)

- Source: Dock.app `pt_BR.lproj/DockMenus.strings` (not in the pile).

## Dock pin nudge (`main.dockPinNudge.*`, `settings.behavior.dockPin*`)

- Accept copies Apple's `Adicionar ao Dock`, not `fixar`. `Não precisa` over `Não, valeu` (slangy). `há alguns dias`:
  the threshold can change.

## Show in Finder offer (`main.reveal*`, `settings.behavior.reveal*`)

- `“Mostrar no Finder”` quoted, identical wherever named. `há um tempo`, never a number; explain, never apologize.

## macOS pane names, Apple menu items, and the example email (`settings.updates.emailPlaceholder`, `askCmdr.renameUndo.*`, `menu.app.*`)

- From the macOS bundles: `Conta Apple` (not `da Apple`), `Itens de Início de Sessão e Extensões`.

## Ask Cmdr names only the chat panel (`askCmdr.wake*`, `settings.askCmdr.*`, `ai.cloudConsent.askCmdr.*`)

- `chat`, `conversar`, `conversa` each follow their own key's English.

## Bulk-rename review (`askCmdr.renameReview.*`, `askCmdr.tool.proposeRenamePlan.*`)

- `Permitir` / `Negar` over `Recusar`: an approval gate. `trocar os nomes desses arquivos entre si`: `girar` reads as
  rotating images.

## What Ask Cmdr reads inside files (`askCmdr.tool.inspectFile.*`, `ai.cloudConsent.askCmdr.*`)

- `detalhes da câmera`, never `metadados`. `onde ela foi tirada`, since `localização` alone reads as the path.

## Tool lines (`askCmdr.tool.*`, `askCmdr.toolGroup.*`, `askCmdr.turnStats.*`)

- Bare third-person past (`Listou`); notes with no line subject name `a IA` or `O Cmdr`, never a pronoun.

## Cloud AI consent (`ai.cloudConsent.*`, `askCmdr.gate.*`)

- `Ative “Permitir IA na nuvem”` reproduces the label. `serviço` vs `provedor` follow each key's English.

## AI provider setup (`onboarding.cloudSetup.*`)

- endpoint → `ponto de extremidade` (MS; Apple is silent).

## Image index (`fileExplorer.imageIndex.*`, `settings.mediaIndex.*`, `search.imageResults.*`, `askCmdr.tool.imageFacts*`)

- badge → `selo` over `distintivo` (police) and `emblema` (heraldry). A pass → `rodada`. Junk → `descartáveis` (`Lixo`
  is the Trash). `fotos` vs `imagens` follow the English.

## Drive scan (`indexing.*`, `fileExplorer.navigation.driveIndex.*`, `settings.indexing.*`, `errors.write.deviceDisconnected.*`/`moveNotConfirmed.*`)

- `Desativado com a indexação` stays short: it renders only under that toggle.
- Stale phone index: never mention disconnecting (the phone never reports changes). `os arquivos do celular` over
  `dele`, which would agree with `{name}`.
- Sided lines say `disco`, generic ones `dispositivo` (phones and servers too). Don't unify.
- `moveNotConfirmed` is neither failure nor loss: `Dê uma olhada em`.
- The label's `windows` branch is `Indexação de unidades`, quoted byte for byte by the Windows pointers; the plain
  onboarding title keeps `disco` (allowlisted in `i18n-term-consistency`).

## Server pane, sign in, and forget (`servers.*`, `fileExplorer.navigation.connection*`, `fileExplorer.network.*`)

- `iniciar sessão`. Disconnect a server, never `Ejetar`. The forget/remove confirms write the noun
  (`tira esse servidor`), never a pronoun on `{name}`. `notConnected` → `Não conectado a {name}` (review queue).

## Servers (`servers.hub.*`, `commands.servers*`, `shortcuts.scope.*`)

- `Status` over Apple's `Estado`, matching `licensing.section.labelStatus` (review queue). nearby → `por perto`
  (`Próximo` is "next").

## Server sheet and host keys (`servers.sheet.*`, `servers.hostKey.*`, `servers.paneState.*`, `goToPath.dialog.*`)

- Browse (file picker) → `Escolher…` (Apple) over `Navegar` (archives) and MS `Procurar…`; allowlisted in
  `i18n-term-consistency`. passphrase → `frase-senha` (Apple).
- `quem cuida do servidor` avoids `o dono`; `A chave do servidor mudou`, since `dele` would lean on `{name}`.

### NFS exports (`servers.sheet.nfs*`, `servers.refusal.export*`/`reservedPortRequired`)

- export → `exportação` (IBM, Oracle) over `compartilhamento`, which stays SMB's. Owner lines say
  `a quem pertencem os arquivos`, dodging `dono`.

## Reconnect and key-only sign-in (`servers.paneState.*`)

- `Abra-o de novo` is safe: `servidor` is the only masculine candidate.

## Pin, unpin, and trusted host keys (`menu.network.*`, `servers.pinHint.*`, `settings.servers.*`, `settings.adb.*`)

- `Fixar` / `Desafixar`. `Confiável desde`: `confiar em` doesn't passivize. `grupo longo` isn't Portuguese, so
  `está ficando grande`.

## ADB settings (`settings.fileOperations.adb*`)

- `Localização do adb` (Finder), `por ADB` like `por USB`; `adb` lowercase (the command).

## Android over ADB (`adb.*`, `settings.behavior.adbHintDismissed.*`)

- `Saiba como` over bare `Como`, which doesn't read as a link. `Desconectar`, never `Ejetar`: the phone stays cabled.
  `parou de abrir` over `cancelou` (`Cancelar` is the button).

## Root and start folder (`servers.sheet.rootFolder*`/`startFolder*`, `servers.refusal.*Folder*`/`rootNotFound`)

- `pasta raiz` (never `raíz`), `pasta inicial`; `pasta pessoal` is the home folder. `nunca sobe além` avoids
  `sobe acima`.

## Onboarding (`onboarding.*`)

- `Rede Local` quoted as the macOS privacy row. `processo nativo do macOS` over MS `manipulador`.
- `stepAi.local.tooltip` quotes `stepAi.cloud.label` byte for byte: change together. `burro` for the deliberately blunt
  "dumber".

## Full disk access badge (`onboarding.fdaBadge.*`)

- `Sem acesso total ao disco`, equal to `onboarding.stepAi.bannerTitle.denied`; the aria opens with it.

## Favorites menu (`commands.favorites*`, `fileExplorer.navigation.favorites*`, `menu.go.showFavorites`)

- `Favoritos` capitalized only where the English names the section. `já está nos favoritos` over `já é um favorito`
  (clashes with `pasta`). `pressione`, never `aperte`.

## Viewer fetch pane (`viewer.pull.*`, `viewer.error.*`)

- `Obtendo` (Finder) over `Baixando` (a local archive downloads nothing) and `Buscando` (search).

## Mount and share-list failures (`errors.mount.*`, `errors.shareList.*`, `fileExplorer.network.osMountFallback.*`, `fileOperations.transferProgress.lookAlikeHint`, `errors.*.ambiguousName*`)

- NetAuthAgent.app (not in the pile) is Tier 1. `shareNotOnServer` can't be fixed by retrying: no `tente novamente`.
- Plain words (`parecem iguais`), no `normalização`. `pasta acima` reads as "listed above".

## F4 text editor (`settings.behavior.textEditorApp.*`, `fileExplorer.edit.*`)

- `Editar arquivos com` takes any app without `no` / `na`.

## Old macOS and old WebKit (`main.oldMacos.*`, `main.oldWebkit.*`, `main.escapeFullScreenHint.*`, `settings.advanced.exitFullScreenOnEscape*`, `settings.analytics.*`, `settings.updates.emailPrivacyNote`, `onboarding.stepBeta.analytics*`)

- `compatível` over `suportado`. `Esc` (AppKit) over `ESC`.
- ❌ `anônimas` (a stable id), ❌ `pseudônimo`: `um identificador aleatório`.

## O original ficou (`errors.write.sourceNotRemoved.*`, `errors.write.permissionDenied.*`, `errors.write.deletePending.*`)

- `apague o original por conta própria`: `você mesmo` marks the masculine.

## What your organization manages (MDM) (`*.managed.*`, `updates.status.*`)

- `O que sua organização gerencia`, `Só verificação manual`: no agreeing participle. `*Off` agrees with its row.

## Require SMB encryption (`settings.network.requireSmbEncryption.*`, `*encryptionRequired*`, `*EncryptionRequired*`)

- Messages quote the label as `o ajuste “…” está ativado`, so the participle agrees with `ajuste`.
- `{provider}` busy lines name the type first (`O provedor {provider}`): a brand's gender is unknown.

## AI suggestions (`suggestedOps.*`)

- `Sugestões da IA`, as `fileOperations.mkdir.aiSuggestions*`. `Por quê:` (tonic, as `Por quê?`).

## Tell me about this (`aboutThis.*`, `commands.fileTellMeAbout.*`, `ai.cloudConsent.aboutThis.*`)

- `Fale sobre isto` (`Fale-me` is stiff, `Me fale` proclisis); card → `ficha`. Headlines dodge `{what}`'s gender with
  nouns (`cópia feita`).
- AI take → `comentário da IA` over `opinião` (the AI holds no view). Library → `Biblioteca` (Finder).

## Compare by content (`compare.*`, `commands.compare*`, `menu.file.compareByContent`)

- `Comparar por conteúdo` (TC `Comparação por conteúdo`, DC `Comparar`); in prose `a comparação por conteúdo`. A change
  block → `alteração` (catalog `Nenhuma alteração`), DC's `diferença` only where English says difference.
- whitespace → `espaços em branco` (git); line ending → `final de linha` (MS `delimitador` is jargon). Row words agree
  with `linha`: `Removida` / `Adicionada` / `Alterada` (allowlisted beside `Adicionado`).

## Synchronize folders (`sync.*`, `commands.synchronizeFolders*`, `settings.sync.*`)

- `Sincronizar pastas` (Double Commander pt-BR); modes `Apenas comparar` / `Nos dois sentidos` / `Atualizar →` /
  `Espelhar →`. Sides are `à esquerda` / `à direita` and `a pasta da esquerda`, never a gendered `{side}` article.
- set aside → `deixar de lado` (catalog `deixado de lado`), never `guardar`. Start button `Iniciar`, apart from
  Multi-rename's range noun `Início`; the row word agrees with `linha` (`Selecionada`).

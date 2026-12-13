// Minimal ambient declarations for the VS Code Extension API used by vscode-dmrun.
// Keeps the extension completely zero-bloat with no runtime node_modules required.

declare module "vscode" {
  export interface Disposable {
    dispose(): void;
  }

  export interface CancellationToken {
    readonly isCancellationRequested: boolean;
    onCancellationRequested(listener: () => void): Disposable;
  }

  export class Uri {
    readonly scheme: string;
    readonly authority: string;
    readonly path: string;
    readonly query: string;
    readonly fragment: string;
    readonly fsPath: string;
    toString(skipEncoding?: boolean): string;
    static file(path: string): Uri;
    static parse(value: string, strict?: boolean): Uri;
  }

  export class Position {
    readonly line: number;
    readonly character: number;
    constructor(line: number, character: number);
  }

  export class Range {
    readonly start: Position;
    readonly end: Position;
    constructor(start: Position, end: Position);
    constructor(startLine: number, startCharacter: number, endLine: number, endCharacter: number);
  }

  export class Selection extends Range {
    readonly anchor: Position;
    readonly active: Position;
    readonly isEmpty: boolean;
  }

  export class Location {
    uri: Uri;
    range: Range;
    constructor(uri: Uri, rangeOrPosition: Range | Position);
  }

  export class MarkdownString {
    value: string;
    isTrusted?: boolean;
    constructor(value?: string, supportThemeIcons?: boolean);
    appendCodeblock(value: string, language?: string): MarkdownString;
    appendMarkdown(value: string): MarkdownString;
  }

  export class Hover {
    contents: MarkdownString | MarkdownString[];
    range?: Range;
    constructor(contents: MarkdownString | MarkdownString[], range?: Range);
  }

  export enum CompletionItemKind {
    Text = 0,
    Method = 1,
    Function = 2,
    Constructor = 3,
    Field = 4,
    Variable = 5,
    Class = 6,
    Interface = 7,
    Module = 8,
    Property = 9,
    Unit = 10,
    Value = 11,
    Enum = 12,
    Keyword = 13,
    Snippet = 14,
    Color = 15,
    File = 16,
    Reference = 17,
    Folder = 18,
    EnumMember = 19,
    Constant = 20,
    Struct = 21,
    Event = 22,
    Operator = 23,
    TypeParameter = 24
  }

  export class CompletionItem {
    label: string;
    kind?: CompletionItemKind;
    detail?: string;
    documentation?: string | MarkdownString;
    sortText?: string;
    filterText?: string;
    insertText?: string;
    constructor(label: string, kind?: CompletionItemKind);
  }

  export class CompletionList {
    isIncomplete?: boolean;
    items: CompletionItem[];
    constructor(items?: CompletionItem[], isIncomplete?: boolean);
  }

  export interface CompletionContext {
    readonly triggerKind: number;
    readonly triggerCharacter?: string;
  }

  export enum SymbolKind {
    File = 0,
    Module = 1,
    Namespace = 2,
    Package = 3,
    Class = 4,
    Method = 5,
    Property = 6,
    Field = 7,
    Constructor = 8,
    Enum = 9,
    Interface = 10,
    Function = 11,
    Variable = 12,
    Constant = 13,
    String = 14,
    Number = 15,
    Boolean = 16,
    Array = 17,
    Object = 18,
    Key = 19,
    Null = 20,
    EnumMember = 21,
    Struct = 22,
    Event = 23,
    Operator = 24,
    TypeParameter = 25
  }

  export class DocumentSymbol {
    name: string;
    detail: string;
    kind: SymbolKind;
    range: Range;
    selectionRange: Range;
    children: DocumentSymbol[];
    constructor(
      name: string,
      detail: string,
      kind: SymbolKind,
      range: Range,
      selectionRange: Range
    );
  }

  export class SymbolInformation {
    name: string;
    containerName: string;
    kind: SymbolKind;
    location: Location;
    constructor(name: string, kind: SymbolKind, containerName: string, location: Location);
  }

  export enum DiagnosticSeverity {
    Error = 0,
    Warning = 1,
    Information = 2,
    Hint = 3
  }

  export class DiagnosticRelatedInformation {
    location: Location;
    message: string;
    constructor(location: Location, message: string);
  }

  export class Diagnostic {
    range: Range;
    message: string;
    severity: DiagnosticSeverity;
    source?: string;
    code?: string | number;
    relatedInformation?: DiagnosticRelatedInformation[];
    constructor(range: Range, message: string, severity?: DiagnosticSeverity);
  }

  export interface DiagnosticCollection extends Disposable {
    readonly name: string;
    set(uri: Uri, diagnostics: readonly Diagnostic[] | undefined): void;
    delete(uri: Uri): void;
    clear(): void;
  }

  export enum InlayHintKind {
    Type = 1,
    Parameter = 2
  }

  export class InlayHint {
    position: Position;
    label: string;
    kind?: InlayHintKind;
    tooltip?: string | MarkdownString;
    paddingLeft?: boolean;
    paddingRight?: boolean;
    constructor(position: Position, label: string, kind?: InlayHintKind);
  }

  export interface TextLine {
    readonly lineNumber: number;
    readonly text: string;
    readonly range: Range;
  }

  export interface TextDocument {
    readonly uri: Uri;
    readonly fileName: string;
    readonly languageId: string;
    readonly version: number;
    readonly isDirty: boolean;
    readonly lineCount: number;
    getText(range?: Range): string;
    lineAt(line: number): TextLine;
    save(): Thenable<boolean>;
  }

  export interface TextDocumentChangeEvent {
    readonly document: TextDocument;
    readonly contentChanges: readonly { text: string }[];
  }

  export interface TextEditor {
    readonly document: TextDocument;
    readonly selection: Selection;
  }

  export interface WorkspaceFolder {
    readonly uri: Uri;
    readonly name: string;
    readonly index: number;
  }

  export interface WorkspaceConfiguration {
    get<T>(section: string): T | undefined;
    get<T>(section: string, defaultValue: T): T;
  }

  export interface ConfigurationChangeEvent {
    affectsConfiguration(section: string): boolean;
  }

  export interface DocumentFilter {
    readonly language?: string;
    readonly scheme?: string;
    readonly pattern?: string;
  }

  export type DocumentSelector = DocumentFilter | readonly DocumentFilter[] | string;

  export interface OutputChannel extends Disposable {
    readonly name: string;
    append(value: string): void;
    appendLine(value: string): void;
    clear(): void;
    show(preserveFocus?: boolean): void;
  }

  export enum StatusBarAlignment {
    Left = 1,
    Right = 2
  }

  export interface StatusBarItem extends Disposable {
    alignment: StatusBarAlignment;
    priority?: number;
    text: string;
    tooltip?: string | MarkdownString;
    command?: string;
    show(): void;
    hide(): void;
  }

  export interface Terminal extends Disposable {
    readonly name: string;
    sendText(text: string, addNewLine?: boolean): void;
    show(preserveFocus?: boolean): void;
  }

  export interface TerminalOptions {
    name?: string;
    cwd?: string;
    env?: Record<string, string | null | undefined>;
  }

  export interface QuickPickItem {
    label: string;
    description?: string;
    detail?: string;
  }

  export interface QuickPickOptions {
    placeHolder?: string;
    title?: string;
  }

  export interface DebugConfiguration {
    type: string;
    name: string;
    request: string;
    [key: string]: unknown;
  }

  export interface DebugSession {
    readonly id: string;
    readonly type: string;
    readonly name: string;
    readonly workspaceFolder?: WorkspaceFolder;
    readonly configuration: DebugConfiguration;
  }

  export class DebugAdapterExecutable {
    readonly command: string;
    readonly args: string[];
    constructor(command: string, args?: string[]);
  }

  export interface DebugAdapterDescriptorFactory {
    createDebugAdapterDescriptor(
      session: DebugSession,
      executable: DebugAdapterExecutable | undefined
    ): DebugAdapterExecutable | undefined | Thenable<DebugAdapterExecutable | undefined>;
  }

  export interface DebugConfigurationProvider {
    provideDebugConfigurations?(
      folder: WorkspaceFolder | undefined,
      token?: CancellationToken
    ): DebugConfiguration[] | Thenable<DebugConfiguration[]>;
    resolveDebugConfiguration?(
      folder: WorkspaceFolder | undefined,
      debugConfiguration: DebugConfiguration,
      token?: CancellationToken
    ): DebugConfiguration | undefined | null | Thenable<DebugConfiguration | undefined | null>;
  }

  export interface ExtensionContext {
    readonly subscriptions: Disposable[];
    readonly extensionPath: string;
  }

  export namespace workspace {
    export const workspaceFolders: readonly WorkspaceFolder[] | undefined;
    export const textDocuments: readonly TextDocument[];
    export function getConfiguration(section?: string): WorkspaceConfiguration;
    export function onDidOpenTextDocument(listener: (doc: TextDocument) => void): Disposable;
    export function onDidChangeTextDocument(
      listener: (event: TextDocumentChangeEvent) => void
    ): Disposable;
    export function onDidSaveTextDocument(listener: (doc: TextDocument) => void): Disposable;
    export function onDidCloseTextDocument(listener: (doc: TextDocument) => void): Disposable;
    export function onDidChangeConfiguration(
      listener: (event: ConfigurationChangeEvent) => void
    ): Disposable;
  }

  export namespace window {
    export const activeTextEditor: TextEditor | undefined;
    export const terminals: readonly Terminal[];
    export function createOutputChannel(name: string): OutputChannel;
    export function createStatusBarItem(
      alignment?: StatusBarAlignment,
      priority?: number
    ): StatusBarItem;
    export function createTerminal(options?: TerminalOptions): Terminal;
    export function showInformationMessage<T extends string>(
      message: string,
      ...items: T[]
    ): Thenable<T | undefined>;
    export function showWarningMessage<T extends string>(
      message: string,
      ...items: T[]
    ): Thenable<T | undefined>;
    export function showErrorMessage<T extends string>(
      message: string,
      ...items: T[]
    ): Thenable<T | undefined>;
    export function showQuickPick<T extends QuickPickItem>(
      items: readonly T[],
      options?: QuickPickOptions
    ): Thenable<T | undefined>;
  }

  export namespace commands {
    export function registerCommand(
      command: string,
      callback: (...args: unknown[]) => unknown
    ): Disposable;
  }

  export namespace languages {
    export function createDiagnosticCollection(name?: string): DiagnosticCollection;
    export function registerCompletionItemProvider(
      selector: DocumentSelector,
      provider: {
        provideCompletionItems(
          document: TextDocument,
          position: Position,
          token: CancellationToken,
          context: CompletionContext
        ): Thenable<CompletionItem[] | CompletionList | undefined> | CompletionItem[] | undefined;
      },
      ...triggerCharacters: string[]
    ): Disposable;
    export function registerDefinitionProvider(
      selector: DocumentSelector,
      provider: {
        provideDefinition(
          document: TextDocument,
          position: Position,
          token: CancellationToken
        ): Thenable<Location | Location[] | undefined> | Location | Location[] | undefined;
      }
    ): Disposable;
    export function registerHoverProvider(
      selector: DocumentSelector,
      provider: {
        provideHover(
          document: TextDocument,
          position: Position,
          token: CancellationToken
        ): Thenable<Hover | undefined> | Hover | undefined;
      }
    ): Disposable;
    export function registerDocumentSymbolProvider(
      selector: DocumentSelector,
      provider: {
        provideDocumentSymbols(
          document: TextDocument,
          token: CancellationToken
        ): Thenable<DocumentSymbol[] | undefined> | DocumentSymbol[] | undefined;
      }
    ): Disposable;
    export function registerWorkspaceSymbolProvider(provider: {
      provideWorkspaceSymbols(
        query: string,
        token: CancellationToken
      ): Thenable<SymbolInformation[] | undefined> | SymbolInformation[] | undefined;
    }): Disposable;
    export function registerInlayHintsProvider(
      selector: DocumentSelector,
      provider: {
        provideInlayHints(
          document: TextDocument,
          range: Range,
          token: CancellationToken
        ): Thenable<InlayHint[] | undefined> | InlayHint[] | undefined;
      }
    ): Disposable;
  }

  export namespace debug {
    export function registerDebugAdapterDescriptorFactory(
      debugType: string,
      factory: DebugAdapterDescriptorFactory
    ): Disposable;
    export function registerDebugConfigurationProvider(
      debugType: string,
      provider: DebugConfigurationProvider
    ): Disposable;
  }

  export namespace env {
    export function openExternal(target: Uri): Thenable<boolean>;
  }
}

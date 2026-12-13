// Minimal offline ambient declarations for Node.js built-ins used by vscode-dmrun.
// Allows `tsc -p tsconfig.json --noEmit` to type-check strictly with zero node_modules.

declare namespace NodeJS {
  export interface Timeout {}
}

declare function setTimeout(callback: (...args: unknown[]) => void, ms?: number): NodeJS.Timeout;
declare function clearTimeout(timeoutId: NodeJS.Timeout | undefined): void;

declare class URL {
  href: string;
  protocol: string;
  hostname: string;
  port: string;
  pathname: string;
  search: string;
  constructor(input: string, base?: string);
}

declare class Buffer extends Uint8Array {
  readonly __nodeBufferBrand: unique symbol;
  static alloc(size: number): Buffer;
  static from(str: string, encoding?: string): Buffer;
  static from(arrayBuffer: ArrayBufferLike, byteOffset?: number, length?: number): Buffer;
  static isBuffer(obj: unknown): obj is Buffer;
  static concat(list: readonly Uint8Array[]): Buffer;
  indexOf(value: Buffer | string | number, byteOffset?: number): number;
  subarray(begin?: number, end?: number): Buffer;
  toString(encoding?: string, start?: number, end?: number): string;
}

declare const process: {
  readonly pid: number;
  readonly platform: string;
  readonly env: Record<string, string | undefined>;
};

declare module "url" {
  export function pathToFileURL(path: string): URL;
}

declare module "os" {
  export function homedir(): string;
}

declare module "path" {
  export const sep: string;
  export const delimiter: string;
  export function join(...paths: string[]): string;
  export function resolve(...paths: string[]): string;
  export function dirname(p: string): string;
  export function basename(p: string): string;
  export function extname(p: string): string;
  export function relative(from: string, to: string): string;
  export function isAbsolute(p: string): boolean;
}

declare module "fs" {
  export const constants: { readonly X_OK: number };
  export interface Stats {
    isFile(): boolean;
  }
  export interface Dirent {
    readonly name: string;
    isFile(): boolean;
  }
  export function existsSync(p: string): boolean;
  export function statSync(p: string): Stats;
  export function accessSync(p: string, mode?: number): void;
  export function readFileSync(p: string, encoding: "utf8"): string;
  export function readdirSync(p: string): string[];
  export function readdirSync(p: string, options: { withFileTypes: true }): Dirent[];
}

declare module "child_process" {
  export interface ReadableStream {
    on(event: "data", listener: (chunk: Buffer) => void): this;
  }
  export interface WritableStream {
    readonly writable: boolean;
    write(chunk: Buffer | string): boolean;
    end(): void;
  }
  export interface ChildProcessWithoutNullStreams {
    readonly stdin: WritableStream;
    readonly stdout: ReadableStream;
    readonly stderr: ReadableStream;
    readonly killed: boolean;
    readonly exitCode: number | null;
    kill(signal?: string): boolean;
    once(event: "error", listener: (err: Error) => void): this;
    once(event: "exit", listener: (code: number | null, signal: string | null) => void): this;
  }
  export function spawn(
    command: string,
    args: readonly string[],
    options?: { cwd?: string; stdio?: unknown; windowsHide?: boolean }
  ): ChildProcessWithoutNullStreams;
  export function execFile(
    file: string,
    args: readonly string[],
    options: { cwd?: string; timeout?: number; maxBuffer?: number },
    callback: (error: Error | null, stdout: string, stderr: string) => void
  ): void;
}

declare module "http" {
  export interface IncomingMessage {
    readonly statusCode?: number;
    on(event: "data", listener: (chunk: Buffer) => void): this;
    on(event: "end", listener: () => void): this;
  }
  export interface ClientRequest {
    on(event: "timeout", listener: () => void): this;
    on(event: "error", listener: (err: Error) => void): this;
    write(chunk: Buffer | string): boolean;
    end(): void;
    destroy(err?: Error): void;
  }
  export interface RequestOptions {
    protocol?: string;
    hostname?: string;
    port?: string | number;
    path?: string;
    method?: string;
    headers?: Record<string, string | number>;
    timeout?: number;
  }
  export function request(
    options: RequestOptions,
    callback: (res: IncomingMessage) => void
  ): ClientRequest;
}

declare module "https" {
  import type { ClientRequest, IncomingMessage, RequestOptions } from "http";
  export function request(
    options: RequestOptions,
    callback: (res: IncomingMessage) => void
  ): ClientRequest;
}

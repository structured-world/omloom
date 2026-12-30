import { spawn, type ChildProcess } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

/** Runs against a fresh host, which is ready once it announces its address. The limits only end a host that hangs. */
export async function withFieldHost<Result>(
  run: (url: string) => Promise<Result>,
  {
    command = ['target/debug/omloom-dev'],
    parent = tmpdir(),
    startup = AbortSignal.timeout(300_000),
    shutdownMs = 60_000,
    /** An inventory that outlives this host; without it the host starts empty. */
    kept = undefined as string | undefined,
  } = {},
): Promise<Result> {
  const data = kept ?? (await mkdtemp(join(parent, 'omloom-field-ui-')));
  const [program, ...args] = command as [string, ...string[]];
  let host: ChildProcess | undefined;
  try {
    const child = (host = spawn(
      program,
      [...args, '--data', data, '--ui', 'dist/app', '--fixture', 'operator'],
      { stdio: ['ignore', 'pipe', 'pipe'] },
    ));
    const url = await new Promise<string>((resolve, reject) => {
      let log = '';
      startup.addEventListener('abort', () => reject(Error(`Startup abandoned: ${log}`)), {
        once: true,
      });
      child.stdout.on('data', (chunk) => {
        log += chunk;
        const match = log.match(/http:\/\/127\.0\.0\.1:\d+/);
        if (match) resolve(match[0]);
      });
      child.stderr.on('data', (chunk) => {
        log += chunk;
      });
      child.once('error', reject);
      child.once('exit', (code) => reject(Error(`Host exited ${code}: ${log}`)));
    });
    return await run(url);
  } finally {
    try {
      const child = host;
      if (child?.pid !== undefined && child.exitCode === null && child.signalCode === null) {
        const exit = new Promise((resolve) => child.once('exit', resolve));
        child.kill('SIGINT');
        const force = setTimeout(() => child.kill('SIGKILL'), shutdownMs);
        try {
          await exit;
        } finally {
          clearTimeout(force);
        }
      }
    } finally {
      if (!kept) await rm(data, { recursive: true, force: true });
    }
  }
}

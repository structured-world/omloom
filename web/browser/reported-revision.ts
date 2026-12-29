import type { Page } from '@playwright/test';

/** One gRPC-Web message and an OK trailer, after which the browser connects again. */
function streamed(message: Uint8Array) {
  const frame = (flag: number, body: Uint8Array) => {
    const head = Buffer.alloc(5);
    head.writeUInt8(flag, 0);
    head.writeUInt32BE(body.length, 1);
    return Buffer.concat([head, body]);
  };
  return Buffer.concat([frame(0, message), frame(0x80, Buffer.from('grpc-status:0\r\n'))]);
}

/** Replaces the live stream, so a test decides when the page learns the current revision. */
export async function reportedRevision(
  page: Page,
  encode: (revision: bigint) => Uint8Array,
  revision: () => Promise<bigint>,
) {
  let reported = await revision();
  await page.route('**/omloom.workspace.v1.Workspace/Watch', (route) =>
    route.fulfill({
      contentType: 'application/grpc-web+proto',
      body: streamed(encode(reported)),
    }),
  );
  return async function report() {
    reported = await revision();
    // The second answer proves that the first one was handled.
    for (let i = 0; i < 2; i++)
      await page.waitForResponse((response) => response.url().endsWith('/Watch'));
  };
}

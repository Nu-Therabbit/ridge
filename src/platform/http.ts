/** Far more than any of the services the page asks sends (as JSON_MAX in src-tauri/src/body.rs). */
const JSON_MAX = 8 * 1024 * 1024;

/**
 * The answer's JSON, given up once it is longer than `max` bytes. They are counted as they arrive, unpacked: Content-Length can be
 * missing, wrong or that of a compressed answer.
 */
// `any`, like Response.json(): each caller checks what it reads.
export async function readJson(res: Response, max = JSON_MAX): Promise<any> {
  if (!res.body) return res.json();
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let text = "";
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return JSON.parse(text + decoder.decode());
    size += value.byteLength;
    if (size > max) {
      // Ends the download too.
      void reader.cancel().catch(() => {});
      throw new Error("answer too large");
    }
    text += decoder.decode(value, { stream: true });
  }
}

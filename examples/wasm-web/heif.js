import { convertHeic, LibheifDecoder } from "@keeratita/heic-converter";
import wasmUrl from "@keeratita/heic-converter/wasm?url";

export async function prepareHeif(input) {
  const decoder = new LibheifDecoder({ locateFile: () => wasmUrl });
  try {
    return await convertHeic(input, {
      decoder,
      to: "jpeg",
      quality: 0.98,
      maxWidth: 4800,
      maxHeight: 4800,
    });
  } finally {
    decoder.free();
  }
}

/**
 * Client-side Boot Video encoder for Gamebit Boot Video Studio.
 *
 * Converts ANY browser-playable video (.mp4, .webm, .mov, .gif) into a native
 * `SLVD` v1 container (720×480 RGB565 LE + LZ4 raw blocks + 44.1 kHz stereo PCM)
 * directly on the user's phone or PC — zero server-side ffmpeg required!
 */

export const SLOTVID_WIDTH = 720
export const SLOTVID_HEIGHT = 480
export const SLOTVID_MAX_DURATION_SEC = 15
export const SLOTVID_SAMPLE_RATE = 44100

/**
 * Pure TypeScript LZ4 block compressor (compatible with `lz4_flex::block::decompress_into`
 * and Python `lz4.block.compress(raw, store_size=False)`).
 */
export function lz4CompressBlock(src: Uint8Array): Uint8Array<ArrayBuffer> {
  const n = src.length
  if (n === 0) return new Uint8Array(new ArrayBuffer(0))
  // For tiny inputs, emit a single literal sequence
  if (n < 16) {
    return emitLiteralsOnly(src)
  }

  const hashSize = 1 << 14
  const hashTable = new Int32Array(hashSize)
  hashTable.fill(-1)

  const maxOut = n + Math.floor(n / 255) + 32
  const out = new Uint8Array(new ArrayBuffer(maxOut))
  let op = 0
  let anchor = 0
  let ip = 0
  const mflimit = n - 12
  const matchLimit = n - 5

  const hash4 = (pos: number): number => {
    const v =
      ((src[pos] ?? 0) |
        ((src[pos + 1] ?? 0) << 8) |
        ((src[pos + 2] ?? 0) << 16) |
        ((src[pos + 3] ?? 0) << 24)) >>>
      0
    return (Math.imul(v, 2654435761) >>> 18) & (hashSize - 1)
  }

  while (ip < mflimit) {
    const h = hash4(ip)
    const ref = hashTable[h] ?? -1
    hashTable[h] = ip

    if (
      ref < 0 ||
      ip - ref > 65535 ||
      src[ref] !== src[ip] ||
      src[ref + 1] !== src[ip + 1] ||
      src[ref + 2] !== src[ip + 2] ||
      src[ref + 3] !== src[ip + 3]
    ) {
      ip++
      continue
    }

    // Found a match >= 4 bytes
    const litLen = ip - anchor
    const tokenPos = op++
    let token = 0

    // Write literal length
    if (litLen >= 15) {
      token |= 0xf0
      let rem = litLen - 15
      while (rem >= 255) {
        out[op++] = 255
        rem -= 255
      }
      out[op++] = rem
    } else {
      token |= litLen << 4
    }

    // Copy literals
    out.set(src.subarray(anchor, ip), op)
    op += litLen

    // Write match offset (little-endian u16)
    const offset = ip - ref
    out[op++] = offset & 0xff
    out[op++] = (offset >> 8) & 0xff

    // Extend match
    let mLen = 4
    while (ip + mLen < matchLimit && src[ref + mLen] === src[ip + mLen]) {
      mLen++
    }
    const extra = mLen - 4
    if (extra >= 15) {
      token |= 0x0f
      let rem = extra - 15
      while (rem >= 255) {
        out[op++] = 255
        rem -= 255
      }
      out[op++] = rem
    } else {
      token |= extra
    }
    out[tokenPos] = token

    ip += mLen
    anchor = ip
  }

  // Last literals
  const lastLit = n - anchor
  if (lastLit >= 15) {
    out[op++] = 0xf0
    let rem = lastLit - 15
    while (rem >= 255) {
      out[op++] = 255
      rem -= 255
    }
    out[op++] = rem
  } else {
    out[op++] = lastLit << 4
  }
  out.set(src.subarray(anchor, n), op)
  op += lastLit

  return out.slice(0, op)
}

function emitLiteralsOnly(src: Uint8Array): Uint8Array<ArrayBuffer> {
  const n = src.length
  const extra = n >= 15 ? Math.floor((n - 15) / 255) + 1 : 0
  const out = new Uint8Array(new ArrayBuffer(1 + extra + n))
  let op = 0
  if (n >= 15) {
    out[op++] = 0xf0
    let rem = n - 15
    while (rem >= 255) {
      out[op++] = 255
      rem -= 255
    }
    out[op++] = rem
  } else {
    out[op++] = n << 4
  }
  out.set(src, op)
  return out
}

/** Converts RGBA ImageData bytes directly to packed little-endian RGB565. */
export function rgbaToRgb565(rgba: Uint8ClampedArray): Uint8Array<ArrayBuffer> {
  const pixels = Math.floor(rgba.length / 4)
  const out = new Uint8Array(new ArrayBuffer(pixels * 2))
  for (let i = 0; i < pixels; i++) {
    const r = rgba[i * 4] ?? 0
    const g = rgba[i * 4 + 1] ?? 0
    const b = rgba[i * 4 + 2] ?? 0
    const val = ((r & 0xf8) << 8) | ((g & 0xfc) << 3) | (b >> 3)
    out[i * 2] = val & 0xff
    out[i * 2 + 1] = (val >> 8) & 0xff
  }
  return out
}

export interface EncodeOptions {
  width?: number
  height?: number
  fps?: number
  startSec?: number
  durationSec?: number
  includeAudio?: boolean
  onProgress?: (pct: number, label: string) => void
}

/** Packs compressed frames and optional stereo S16LE PCM into an `SLVD` v1 binary blob. */
export function packSlotVid(
  width: number,
  height: number,
  fps: number,
  compFrames: Uint8Array[],
  sampleRate: number,
  channels: number,
  rawAudio: Uint8Array,
): Blob {
  const compAudio = rawAudio.length > 0 ? lz4CompressBlock(rawAudio) : new Uint8Array(0)
  const headerLen = 32
  const tableLen = compFrames.length * 4
  let framesTotal = 0
  for (const f of compFrames) framesTotal += f.length

  const total = headerLen + tableLen + framesTotal + compAudio.length
  const buf = new ArrayBuffer(total)
  const view = new DataView(buf)
  const out = new Uint8Array(buf)

  // Magic "SLVD"
  out[0] = 0x53 // S
  out[1] = 0x4c // L
  out[2] = 0x56 // V
  out[3] = 0x44 // D
  view.setUint8(4, 1) // version
  view.setUint8(5, 1) // RGB565 LE
  view.setUint8(6, channels)
  view.setUint8(7, 0) // flags
  view.setUint16(8, width, true)
  view.setUint16(10, height, true)
  view.setUint16(12, fps, true)
  view.setUint16(14, 1, true) // fps_den
  view.setUint32(16, compFrames.length, true)
  view.setUint32(20, sampleRate, true)
  view.setUint32(24, rawAudio.length, true)
  view.setUint32(28, compAudio.length, true)

  let off = headerLen
  for (const f of compFrames) {
    view.setUint32(off, f.length, true)
    off += 4
  }
  for (const f of compFrames) {
    out.set(f, off)
    off += f.length
  }
  if (compAudio.length > 0) {
    out.set(compAudio, off)
  }
  return new Blob([buf], { type: 'application/octet-stream' })
}

/**
 * Transcodes a user-selected video File into a 720×480 `.slotvid` Blob right inside the browser.
 */
export async function transcodeVideoToSlotVid(
  file: File,
  opts: EncodeOptions = {},
): Promise<Blob> {
  const width = opts.width ?? SLOTVID_WIDTH
  const height = opts.height ?? SLOTVID_HEIGHT
  const fps = Math.max(15, Math.min(60, opts.fps ?? 30))
  const startSec = Math.max(0, opts.startSec ?? 0)
  const includeAudio = opts.includeAudio ?? true

  const url = URL.createObjectURL(file)
  try {
    const video = document.createElement('video')
    video.src = url
    video.muted = true
    video.playsInline = true
    video.preload = 'auto'

    await new Promise<void>((resolve, reject) => {
      video.onloadedmetadata = () => resolve()
      video.onerror = () => reject(new Error('Could not decode video file'))
    })

    const maxDur = Math.max(0.2, Math.min(SLOTVID_MAX_DURATION_SEC, video.duration - startSec))
    const durationSec = Math.max(0.2, Math.min(maxDur, opts.durationSec ?? maxDur))
    const frameCount = Math.max(1, Math.min(900, Math.round(durationSec * fps)))

    const canvas = document.createElement('canvas')
    canvas.width = width
    canvas.height = height
    const ctx = canvas.getContext('2d', { willReadFrequently: true })
    if (!ctx) throw new Error('Canvas 2D unavailable')

    const compFrames: Uint8Array[] = []
    for (let i = 0; i < frameCount; i++) {
      const targetTime = Math.min(video.duration - 0.01, startSec + i / fps)
      await new Promise<void>((resolve) => {
        video.onseeked = () => resolve()
        video.currentTime = targetTime
      })

      ctx.fillStyle = '#000000'
      ctx.fillRect(0, 0, width, height)
      const scale = Math.min(width / video.videoWidth, height / video.videoHeight)
      const dw = video.videoWidth * scale
      const dh = video.videoHeight * scale
      const dx = (width - dw) / 2
      const dy = (height - dh) / 2
      ctx.drawImage(video, dx, dy, dw, dh)

      const img = ctx.getImageData(0, 0, width, height)
      const rgb565 = rgbaToRgb565(img.data)
      compFrames.push(lz4CompressBlock(rgb565))

      if (i % 4 === 0 || i === frameCount - 1) {
        opts.onProgress?.(
          Math.round(((i + 1) / frameCount) * (includeAudio ? 85 : 98)),
          `Encoding frame ${i + 1}/${frameCount}`,
        )
      }
    }

    let rawAudio: Uint8Array<ArrayBuffer> = new Uint8Array(new ArrayBuffer(0))
    if (includeAudio) {
      opts.onProgress?.(90, 'Extracting audio track...')
      rawAudio = await extractAudioPcm(file, startSec, durationSec, SLOTVID_SAMPLE_RATE)
    }

    opts.onProgress?.(98, 'Packing .slotvid container...')
    const blob = packSlotVid(
      width,
      height,
      fps,
      compFrames,
      SLOTVID_SAMPLE_RATE,
      2,
      rawAudio,
    )
    opts.onProgress?.(100, 'Ready!')
    return blob
  } finally {
    URL.revokeObjectURL(url)
  }
}

async function extractAudioPcm(
  file: File,
  startSec: number,
  durationSec: number,
  targetRate: number,
): Promise<Uint8Array<ArrayBuffer>> {
  try {
    const arr = await file.arrayBuffer()
    const AudioCtx = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext
    if (!AudioCtx) return new Uint8Array(new ArrayBuffer(0))
    const ctx = new AudioCtx()
    try {
      const decoded = await ctx.decodeAudioData(arr)
      const startSample = Math.floor(startSec * decoded.sampleRate)
      const outFrames = Math.floor(durationSec * targetRate)
      const pcm = new Int16Array(outFrames * 2)
      const ch0 = decoded.getChannelData(0)
      const ch1 = decoded.numberOfChannels > 1 ? decoded.getChannelData(1) : ch0
      const ratio = decoded.sampleRate / targetRate
      for (let i = 0; i < outFrames; i++) {
        const idx = startSample + Math.floor(i * ratio)
        if (idx >= decoded.length) break
        const l = Math.max(-1, Math.min(1, ch0[idx] ?? 0))
        const r = Math.max(-1, Math.min(1, ch1[idx] ?? 0))
        pcm[i * 2] = Math.round(l * 32767)
        pcm[i * 2 + 1] = Math.round(r * 32767)
      }
      return new Uint8Array(pcm.buffer)
    } finally {
      await ctx.close()
    }
  } catch {
    return new Uint8Array(new ArrayBuffer(0))
  }
}

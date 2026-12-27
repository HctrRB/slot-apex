import { describe, expect, it } from 'vitest'
import { lz4CompressBlock, packSlotVid, rgbaToRgb565 } from './slotvid'

describe('slotvid encoder', () => {
  it('converts RGBA to packed RGB565 little-endian', () => {
    // pure red, pure green, pure blue
    const rgba = new Uint8ClampedArray([255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255])
    const rgb = rgbaToRgb565(rgba)
    expect(rgb.length).toBe(6)
    expect(rgb[0]! | (rgb[1]! << 8)).toBe(0xf800)
    expect(rgb[2]! | (rgb[3]! << 8)).toBe(0x07e0)
    expect(rgb[4]! | (rgb[5]! << 8)).toBe(0x001f)
  })

  it('packs valid SLVD v1 container header with LZ4 blocks', () => {
    const raw = new Uint8Array(720 * 4 * 2)
    raw.fill(0x55)
    const comp = lz4CompressBlock(raw)
    expect(comp.length).toBeGreaterThan(0)
    expect(comp.length).toBeLessThan(raw.length)

    const blob = packSlotVid(720, 4, 30, [comp], 44100, 2, new Uint8Array(16))
    expect(blob.size).toBeGreaterThan(32 + 4 + comp.length)
  })
})

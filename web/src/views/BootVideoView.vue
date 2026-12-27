<script setup lang="ts">
import { onMounted, ref } from 'vue'
import {
  deleteBootVideo,
  getApexState,
  getBootVideos,
  putApexState,
  uploadBootVideo,
  type BootVideoItem,
} from '@/api/apex'
import { transcodeVideoToSlotVid } from '@/lib/slotvid'
import { Film, Trash2, Upload, Volume2, Shuffle, CheckCircle2 } from 'lucide-vue-next'

const videos = ref<BootVideoItem[]>([])
const hasDefault = ref(true)
const hasFfmpeg = ref(false)
const mode = ref<'always' | 'shelf' | 'off'>('always')
const selected = ref('default')
const volume = ref<'match' | 'half' | 'muted'>('match')

const fps = ref(30)
const durationSec = ref(4)
const includeAudio = ref(true)
const encoding = ref(false)
const progress = ref(0)
const statusText = ref('')
const errorText = ref('')
const fileInput = ref<HTMLInputElement | null>(null)
const previewUrl = ref('')

async function refresh() {
  try {
    const data = await getBootVideos()
    videos.value = data.videos
    hasDefault.value = data.hasDefault
    hasFfmpeg.value = data.hasFfmpeg
    mode.value = data.mode
    selected.value = data.selected
    volume.value = data.volume
  } catch (e) {
    errorText.value = String(e)
  }
}

async function savePrefs() {
  errorText.value = ''
  try {
    await putApexState({
      bootVideoMode: mode.value,
      bootVideoFile: selected.value,
      bootVideoVolume: volume.value,
    })
    statusText.value = 'Settings saved'
  } catch (e) {
    errorText.value = String(e)
  }
}

async function onPickFile(ev: Event) {
  const input = ev.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  errorText.value = ''
  encoding.value = true
  progress.value = 0

  try {
    if (file.name.toLowerCase().endsWith('.slotvid')) {
      statusText.value = 'Uploading .slotvid...'
      await uploadBootVideo(file.name, file)
      progress.value = 100
      statusText.value = `Uploaded ${file.name}`
    } else {
      previewUrl.value = URL.createObjectURL(file)
      const blob = await transcodeVideoToSlotVid(file, {
        fps: fps.value,
        durationSec: durationSec.value,
        includeAudio: includeAudio.value,
        onProgress: (pct, label) => {
          progress.value = pct
          statusText.value = label
        },
      })
      const base = file.name.replace(/\.[^.]+$/, '').replace(/[^a-zA-Z0-9._-]/g, '_')
      const targetName = `${base}.slotvid`
      statusText.value = `Uploading ${targetName}...`
      await uploadBootVideo(targetName, blob)
      statusText.value = `Converted & uploaded ${targetName}`
    }
    await refresh()
  } catch (e) {
    errorText.value = String(e)
  } finally {
    encoding.value = false
    if (fileInput.value) fileInput.value.value = ''
  }
}

async function remove(name: string) {
  await deleteBootVideo(name)
  if (selected.value === name) {
    selected.value = 'default'
    await savePrefs()
  }
  await refresh()
}

function fmtSize(n: number) {
  return n >= 1024 * 1024 ? `${(n / 1048576).toFixed(2)} MB` : `${Math.round(n / 1024)} KB`
}

onMounted(async () => {
  await refresh()
  try {
    const s = await getApexState()
    mode.value = s.bootVideoMode
    selected.value = s.bootVideoFile
    volume.value = s.bootVideoVolume
  } catch {
    // ignore
  }
})
</script>

<template>
  <div class="mx-auto max-w-[960px] p-6 space-y-6">
    <div class="flex items-center gap-3">
      <div class="flex h-11 w-11 items-center justify-center rounded-xl bg-muted">
        <Film class="h-6 w-6 text-accent" />
      </div>
      <div>
        <h1 class="text-2xl font-bold tracking-tight">Boot Video Studio</h1>
        <p class="text-sm text-muted-foreground">
          Convert any video (.mp4, .webm, .mov, .gif) into a fast 720×480 RGB565+PCM <code>.slotvid</code> directly in your browser.
        </p>
      </div>
    </div>

    <div class="rounded-xl border border-border bg-card p-5 space-y-4">
      <h2 class="font-semibold">Playback Settings</h2>
      <div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
        <label class="space-y-1 text-sm">
          <span class="text-muted-foreground">Mode</span>
          <select v-model="mode" class="w-full rounded-lg border border-border bg-background px-3 py-2" @change="savePrefs">
            <option value="always">Always</option>
            <option value="shelf">Shelf Only (skip auto-resume)</option>
            <option value="off">Off</option>
          </select>
        </label>
        <label class="space-y-1 text-sm">
          <span class="text-muted-foreground flex items-center gap-1"><Shuffle class="h-3.5 w-3.5" /> Active Video</span>
          <select v-model="selected" class="w-full rounded-lg border border-border bg-background px-3 py-2" @change="savePrefs">
            <option value="default">Default (slot.apex)</option>
            <option value="random">Random from Boot/</option>
            <option v-for="v in videos" :key="v.name" :value="v.name">{{ v.name }}</option>
          </select>
        </label>
        <label class="space-y-1 text-sm">
          <span class="text-muted-foreground flex items-center gap-1"><Volume2 class="h-3.5 w-3.5" /> Volume</span>
          <select v-model="volume" class="w-full rounded-lg border border-border bg-background px-3 py-2" @change="savePrefs">
            <option value="match">Match System</option>
            <option value="half">50%</option>
            <option value="muted">Muted</option>
          </select>
        </label>
      </div>
    </div>

    <div class="rounded-xl border border-border bg-card p-5 space-y-4">
      <h2 class="font-semibold">Convert & Upload Boot Video</h2>
      <div class="grid grid-cols-1 sm:grid-cols-3 gap-4 text-sm">
        <label class="space-y-1">
          <span class="text-muted-foreground">FPS</span>
          <select v-model.number="fps" class="w-full rounded-lg border border-border bg-background px-3 py-2">
            <option :value="24">24 fps (smallest)</option>
            <option :value="30">30 fps (balanced)</option>
            <option :value="60">60 fps (ultra smooth)</option>
          </select>
        </label>
        <label class="space-y-1">
          <span class="text-muted-foreground">Max Duration ({{ durationSec }}s)</span>
          <input v-model.number="durationSec" type="range" min="1" max="15" step="1" class="w-full" />
        </label>
        <label class="flex items-center gap-2 pt-5">
          <input v-model="includeAudio" type="checkbox" class="h-4 w-4" />
          <span>Include Audio (44.1 kHz stereo)</span>
        </label>
      </div>

      <label
        class="flex flex-col items-center justify-center rounded-xl border-2 border-dashed border-border bg-background/50 p-8 cursor-pointer hover:border-primary transition-colors"
      >
        <Upload class="h-8 w-8 text-accent mb-2" />
        <span class="font-semibold">Choose .mp4, .webm, .mov, .gif or .slotvid</span>
        <span class="text-xs text-muted-foreground mt-1">
          Transcodes client-side to 720×480 RGB565 + LZ4 (max 15s){{ hasFfmpeg ? ' · ffmpeg also detected on device' : '' }}
        </span>
        <input ref="fileInput" type="file" accept="video/*,.slotvid,.gif" class="hidden" :disabled="encoding" @change="onPickFile" />
      </label>

      <div v-if="encoding || progress > 0" class="space-y-1">
        <div class="h-2 rounded-full bg-muted overflow-hidden">
          <div class="h-full bg-primary transition-all" :style="{ width: `${progress}%` }" />
        </div>
        <p class="text-xs text-muted-foreground">{{ statusText }} ({{ progress }}%)</p>
      </div>
      <p v-if="!encoding && statusText" class="text-sm text-emerald-500 flex items-center gap-1.5">
        <CheckCircle2 class="h-4 w-4" /> {{ statusText }}
      </p>
      <p v-if="errorText" class="text-sm text-red-500">{{ errorText }}</p>

      <video v-if="previewUrl" :src="previewUrl" controls class="w-full max-w-md rounded-lg border border-border" />
    </div>

    <div class="rounded-xl border border-border bg-card p-5 space-y-3">
      <h2 class="font-semibold">Installed Boot Videos</h2>
      <div class="text-sm flex items-center justify-between py-2 border-b border-border/60">
        <span><strong>default.slotvid</strong> (built-in slot.apex animation)</span>
        <span class="text-xs text-muted-foreground">{{ hasDefault ? 'Installed' : 'Missing' }}</span>
      </div>
      <div v-if="videos.length === 0" class="text-sm text-muted-foreground py-2">
        No custom boot videos uploaded yet.
      </div>
      <div
        v-for="v in videos"
        :key="v.name"
        class="flex items-center justify-between py-2 border-b border-border/40 last:border-0"
      >
        <div>
          <span class="font-medium">{{ v.name }}</span>
          <span class="ml-2 text-xs text-muted-foreground">{{ fmtSize(v.size) }} · {{ v.native ? 'native .slotvid' : 'raw video' }}</span>
        </div>
        <button type="button" class="text-red-500 hover:opacity-80 cursor-pointer p-1" @click="remove(v.name)">
          <Trash2 class="h-4 w-4" />
        </button>
      </div>
    </div>
  </div>
</template>

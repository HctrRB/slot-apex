import { downloadFile, restoreCredentials } from './client'

function authHeaders(): Record<string, string> {
  const pin = localStorage.getItem('slot_pin')
  if (!pin) {
    restoreCredentials()
  }
  const active = localStorage.getItem('slot_pin')
  return active ? { Authorization: `Basic ${btoa(`slot:${active}`)}` } : {}
}

export interface ApexState {
  bootVideoMode: 'always' | 'shelf' | 'off'
  bootVideoFile: string
  bootVideoVolume: 'match' | 'half' | 'muted'
  refreshMode: '120hz' | 'match' | '60hz'
  bfi120hz: boolean
  calibrationProfile: 'neutral' | 'warm' | 'vivid' | 'off'
  customShader: string
  sgbPalettes: boolean
  monoMode: 'auto' | 'on' | 'off'
  speakerEq: 'flat' | 'clarity' | 'warm'
  volumeBoost: '0db' | '3db' | '6db'
  bgmEnabled: boolean
  bgmVolume: number
  bgmShuffle: boolean
  menuHaptics: boolean
  rumbleLevel: 'off' | 'low' | 'medium' | 'high'
  powerProfile: 'balanced' | 'battery' | 'performance'
  hardwareSleep: boolean
  sleepTimeoutMin: number
  quietUnusedUsb: boolean
  idleThrottle: boolean
  rewindBufferMb: 16 | 32 | 64
  rewindSpeed: '1' | '1.5' | '2'
  language: 'en' | 'es'
  cleanTitles: boolean
  cartWear: boolean
  showHidden: boolean
  bluetoothEnabled: boolean
  showHud: boolean
  ledMode: 'normal' | 'night'
  autoSaveSram: boolean
  softPatch: boolean
  runAhead: boolean
  autoDimSec: number
  rtcOffsetHours: number
  tiltButtons: boolean
}

export interface TelemetryData {
  tempC: number | null
  batteryPct: number | null
  charging: boolean
  powerWatts: number | null
}

export interface SaveBackupItem {
  platform: string
  stem: string
  size: number
}

export interface PatchItem {
  platform: string
  name: string
  size: number
}

export interface BootVideoItem {
  name: string
  size: number
  native: boolean
}

export interface BootVideosResponse {
  hasDefault: boolean
  hasFfmpeg: boolean
  mode: 'always' | 'shelf' | 'off'
  selected: string
  volume: 'match' | 'half' | 'muted'
  videos: BootVideoItem[]
}

export interface BiosItem {
  id: string
  system: string
  filename: string
  expectedMd5: string
  expectedSize: number
  present: boolean
  size: number
  validSize: boolean
  note: string
}

export interface RaCachedGame {
  game_id: number
  title: string
  hash: string
  earned_count: number
  total_count: number
  earned_points: number
  total_points: number
}

export interface RaStatus {
  configured: boolean
  enabled: boolean
  username: string
  syncStatus: 'disabled' | 'syncing' | 'ready' | 'offline' | 'attention'
  syncProgress: number | null
  cachedGames: RaCachedGame[]
}

export interface CheatFileItem {
  platform: string
  name: string
  size: number
}

export interface CheatsResponse {
  hasPack: boolean
  files: CheatFileItem[]
}

export interface PlaytimeItem {
  platform: string
  stem: string
  totalSecs: number
  formatted: string
  sessions: number
  lastPlayed: number
}

export async function getApexState(): Promise<ApexState> {
  const res = await fetch('/api/apex-state', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

export async function putApexState(patch: Partial<ApexState>): Promise<ApexState> {
  const res = await fetch('/api/apex-state', {
    method: 'PUT',
    headers: { ...authHeaders(), 'Content-Type': 'application/json' },
    body: JSON.stringify(patch),
  })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

export async function getBootVideos(): Promise<BootVideosResponse> {
  const res = await fetch('/api/boot-videos', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

export async function uploadBootVideo(name: string, data: Blob): Promise<void> {
  const res = await fetch(`/api/boot-videos/${encodeURIComponent(name)}`, {
    method: 'POST',
    headers: authHeaders(),
    body: data,
  })
  if (!res.ok) throw new Error(`Upload failed (${res.status})`)
}

export async function deleteBootVideo(name: string): Promise<void> {
  const res = await fetch(`/api/boot-videos/${encodeURIComponent(name)}`, {
    method: 'DELETE',
    headers: authHeaders(),
  })
  if (!res.ok) throw new Error(`Delete failed (${res.status})`)
}

export async function getBiosList(): Promise<BiosItem[]> {
  const res = await fetch('/api/bios', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  const data = await res.json()
  return data.bios ?? []
}

export async function getRaStatus(): Promise<RaStatus> {
  const res = await fetch('/api/retroachievements', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

export async function saveRaConfig(payload: {
  username?: string
  password?: string
  token?: string
  enabled: boolean
  badges: boolean
  offline?: boolean
}): Promise<{ ok: boolean; username: string; enabled: boolean; score?: number; softcoreScore?: number }> {
  const res = await fetch('/api/retroachievements', {
    method: 'POST',
    headers: { ...authHeaders(), 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  })
  const text = await res.text()
  let data: { error?: string; ok?: boolean; username?: string; enabled?: boolean; score?: number; softcoreScore?: number } = {}
  try {
    data = JSON.parse(text)
  } catch {
    // plain text fallback
  }
  if (!res.ok) throw new Error(data.error || text || `Save failed (${res.status})`)
  return {
    ok: Boolean(data.ok),
    username: data.username ?? payload.username ?? '',
    enabled: Boolean(data.enabled),
    score: data.score,
    softcoreScore: data.softcoreScore,
  }
}

export async function logoutRa(): Promise<void> {
  const res = await fetch('/api/retroachievements', {
    method: 'DELETE',
    headers: authHeaders(),
  })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
}

export async function getCheats(): Promise<CheatsResponse> {
  const res = await fetch('/api/cheats', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

export async function uploadCheatPack(file: File): Promise<void> {
  const res = await fetch('/api/cheats/pack', {
    method: 'POST',
    headers: authHeaders(),
    body: file,
  })
  if (!res.ok) throw new Error(`Upload failed (${res.status})`)
}

export async function uploadCheatFile(platform: string, name: string, content: string | Blob): Promise<void> {
  const res = await fetch(
    `/api/cheats/${encodeURIComponent(platform)}/${encodeURIComponent(name)}`,
    { method: 'POST', headers: authHeaders(), body: content },
  )
  if (!res.ok) throw new Error(`Upload failed (${res.status})`)
}

export async function getShaders(): Promise<string[]> {
  const res = await fetch('/api/shaders', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return (await res.json()).shaders ?? []
}

export async function uploadShader(file: File): Promise<void> {
  const res = await fetch(`/api/shaders/${encodeURIComponent(file.name)}`, {
    method: 'POST',
    headers: authHeaders(),
    body: file,
  })
  if (!res.ok) throw new Error(`Upload failed (${res.status})`)
}

export async function getBgmTracks(): Promise<{ name: string; size: number }[]> {
  const res = await fetch('/api/bgm', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return (await res.json()).tracks ?? []
}

export async function uploadBgmTrack(file: File): Promise<void> {
  const res = await fetch(`/api/bgm/${encodeURIComponent(file.name)}`, {
    method: 'POST',
    headers: authHeaders(),
    body: file,
  })
  if (!res.ok) throw new Error(`Upload failed (${res.status})`)
}

export async function getPlaytime(): Promise<PlaytimeItem[]> {
  const res = await fetch('/api/playtime', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return (await res.json()).games ?? []
}

export async function downloadBackupZip(): Promise<void> {
  await downloadFile('/api/backup.zip', 'slot-apex-backup.zip')
}

export async function getTelemetry(): Promise<TelemetryData> {
  const res = await fetch('/api/telemetry', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

export async function getSaveBackups(): Promise<SaveBackupItem[]> {
  const res = await fetch('/api/save-backups', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return (await res.json()).backups ?? []
}

export async function restoreSaveBackup(platform: string, stem: string): Promise<void> {
  const res = await fetch(
    `/api/save-backups/${encodeURIComponent(platform)}/${encodeURIComponent(stem)}`,
    { method: 'POST', headers: authHeaders() },
  )
  if (!res.ok) throw new Error(`Restore failed (${res.status})`)
}

export async function getPatches(): Promise<PatchItem[]> {
  const res = await fetch('/api/patches', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return (await res.json()).patches ?? []
}

export async function uploadPatch(platform: string, file: File): Promise<void> {
  const res = await fetch(
    `/api/patches/${encodeURIComponent(platform)}/${encodeURIComponent(file.name)}`,
    { method: 'POST', headers: authHeaders(), body: file },
  )
  if (!res.ok) throw new Error(`Upload failed (${res.status})`)
}

export async function deletePatch(platform: string, name: string): Promise<void> {
  const res = await fetch(
    `/api/patches/${encodeURIComponent(platform)}/${encodeURIComponent(name)}`,
    { method: 'DELETE', headers: authHeaders() },
  )
  if (!res.ok) throw new Error(`Delete failed (${res.status})`)
}

export interface BtDevice {
  mac: string
  paired: boolean
  connected: boolean
  icon: string
  kind: 'audio' | 'controller' | 'other'
  name: string
}

export interface BtStatus {
  powered: boolean
  busy: string | null
  error: string | null
  activeAudioMac: string | null
  activeAudioName: string | null
  devices: BtDevice[]
}

export async function getBluetoothStatus(): Promise<BtStatus> {
  const res = await fetch('/api/bluetooth', { headers: authHeaders() })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

export async function bluetoothAction(
  action: 'on' | 'off' | 'scan' | 'refresh' | 'pair' | 'connect' | 'disconnect' | 'forget',
  mac?: string,
): Promise<BtStatus> {
  const res = await fetch('/api/bluetooth', {
    method: 'POST',
    headers: { ...authHeaders(), 'Content-Type': 'application/json' },
    body: JSON.stringify(mac ? { action, mac } : { action }),
  })
  if (!res.ok) throw new Error(`Bluetooth failed (${res.status})`)
  return res.json()
}

export async function toggleHiddenGame(platform: string, rom: string): Promise<boolean> {
  const res = await fetch('/api/hidden', {
    method: 'POST',
    headers: { ...authHeaders(), 'Content-Type': 'application/json' },
    body: JSON.stringify({ platform, rom }),
  })
  if (!res.ok) throw new Error(`Toggle hidden failed (${res.status})`)
  const data = await res.json()
  return Boolean(data.hidden)
}

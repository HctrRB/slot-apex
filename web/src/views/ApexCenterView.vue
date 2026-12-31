<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import {
  bluetoothAction,
  downloadBackupZip,
  getApexState,
  getBgmTracks,
  getBiosList,
  getBluetoothStatus,
  getCheats,
  getPatches,
  getPlaytime,
  getRaStatus,
  getSaveBackups,
  getShaders,
  getTelemetry,
  logoutRa,
  putApexState,
  restoreSaveBackup,
  saveRaConfig,
  uploadBgmTrack,
  uploadCheatFile,
  uploadCheatPack,
  uploadPatch,
  uploadShader,
  type ApexState,
  type BiosItem,
  type BtStatus,
  type CheatsResponse,
  type PatchItem,
  type PlaytimeItem,
  type RaStatus,
  type SaveBackupItem,
  type TelemetryData,
} from '@/api/apex'
import {
  Award,
  Bluetooth,
  CheckCircle2,
  Clock,
  Cpu,
  Download,
  Gamepad2,
  HardDrive,
  Headphones,
  LogOut,
  Music,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Trash2,
  Wand2,
  XCircle,
} from 'lucide-vue-next'

const { locale } = useI18n()
const es = computed(() => locale.value === 'es' || state.value?.language === 'es')
const t = (en: string, sp: string) => (es.value ? sp : en)

const tab = ref<'settings' | 'bluetooth' | 'ra' | 'cheats' | 'saves' | 'media' | 'bios' | 'playtime'>('settings')
const bt = ref<BtStatus>({
  powered: false,
  busy: null,
  error: null,
  activeAudioMac: null,
  activeAudioName: null,
  devices: [],
})
let btTimer: ReturnType<typeof setInterval> | null = null
const state = ref<ApexState | null>(null)
const cheats = ref<CheatsResponse>({ hasPack: false, files: [] })
const ra = ref<RaStatus>({
  configured: false,
  enabled: false,
  username: '',
  syncStatus: 'disabled',
  syncProgress: null,
  cachedGames: [],
})
const bios = ref<BiosItem[]>([])
const shaders = ref<string[]>([])
const bgmTracks = ref<{ name: string; size: number }[]>([])
const playtime = ref<PlaytimeItem[]>([])
const telemetry = ref<TelemetryData | null>(null)
const backups = ref<SaveBackupItem[]>([])
const patches = ref<PatchItem[]>([])
const patchPlatform = ref('GBA')

const raUsername = ref('')
const raPassword = ref('')
const raToken = ref('')
const raEnabled = ref(true)
const raShowToken = ref(false)
const raBusy = ref(false)
const raScoreInfo = ref<{ score: number; softcoreScore: number } | null>(null)

const cheatPlatform = ref('GBA')
const msg = ref('')
const err = ref('')

function notify(ok: string) {
  err.value = ''
  msg.value = ok
}

function fail(e: unknown) {
  msg.value = ''
  err.value = String(e instanceof Error ? e.message : e)
}

const raSyncLabel = computed(() => {
  switch (ra.value.syncStatus) {
    case 'ready':
      return t('Ready', 'Listo')
    case 'syncing':
      return ra.value.syncProgress !== null
        ? t(`Syncing ${ra.value.syncProgress}%`, `Sincronizando ${ra.value.syncProgress}%`)
        : t('Syncing…', 'Sincronizando…')
    case 'offline':
      return t('Offline', 'Sin conexión')
    case 'attention':
      return t('Check account', 'Revisar cuenta')
    default:
      return t('Disabled', 'Desactivado')
  }
})

const raSyncClass = computed(() => {
  switch (ra.value.syncStatus) {
    case 'ready':
      return 'bg-emerald-500/15 text-emerald-500'
    case 'syncing':
      return 'bg-sky-500/15 text-sky-500'
    case 'offline':
      return 'bg-amber-500/15 text-amber-500'
    case 'attention':
      return 'bg-red-500/15 text-red-500'
    default:
      return 'bg-muted text-muted-foreground'
  }
})

const tabs = computed(() => [
  { id: 'settings', label: t('System & Audio', 'Sistema y Audio'), icon: Cpu },
  { id: 'bluetooth', label: 'Bluetooth', icon: Bluetooth },
  { id: 'ra', label: 'RetroAchievements', icon: Award },
  { id: 'cheats', label: t('Cheats', 'Trucos'), icon: Sparkles },
  { id: 'saves', label: t('Saves & Patches', 'Guardados y Parches'), icon: HardDrive },
  { id: 'media', label: t('Shaders & BGM', 'Shaders y Música'), icon: Wand2 },
  { id: 'bios', label: 'BIOS', icon: ShieldCheck },
  { id: 'playtime', label: t('Playtime', 'Tiempo'), icon: Clock },
])

function syncBtPolling() {
  if (btTimer) {
    clearInterval(btTimer)
    btTimer = null
  }
  if (tab.value === 'bluetooth' && bt.value.busy) {
    btTimer = setInterval(async () => {
      try {
        bt.value = await getBluetoothStatus()
        if (!bt.value.busy && btTimer) {
          clearInterval(btTimer)
          btTimer = null
        }
      } catch {
        // ignore transient poll error
      }
    }, 1500)
  }
}

async function refreshBt() {
  try {
    bt.value = await getBluetoothStatus()
    syncBtPolling()
  } catch (e) {
    fail(e)
  }
}

async function runBt(
  action: 'on' | 'off' | 'scan' | 'refresh' | 'pair' | 'connect' | 'disconnect' | 'forget',
  mac?: string,
) {
  try {
    bt.value = await bluetoothAction(action, mac)
    syncBtPolling()
  } catch (e) {
    fail(e)
  }
}

onUnmounted(() => {
  if (btTimer) {
    clearInterval(btTimer)
    btTimer = null
  }
})

async function loadAll() {
  try {
    const [s, c, r, b, sh, bgm, pt, tel, bk, pat] = await Promise.all([
      getApexState(),
      getCheats(),
      getRaStatus(),
      getBiosList(),
      getShaders(),
      getBgmTracks(),
      getPlaytime(),
      getTelemetry().catch(() => null),
      getSaveBackups().catch(() => []),
      getPatches().catch(() => []),
    ])
    state.value = s
    cheats.value = c
    ra.value = r
    raUsername.value = r.username
    raEnabled.value = r.configured ? r.enabled : true
    bios.value = b
    shaders.value = sh
    bgmTracks.value = bgm
    playtime.value = pt
    telemetry.value = tel
    backups.value = bk
    patches.value = pat
    getBluetoothStatus().then((res) => { bt.value = res }).catch(() => {})
  } catch (e) {
    fail(e)
  }
}

async function refreshRa() {
  try {
    ra.value = await getRaStatus()
    raUsername.value = ra.value.username || raUsername.value
    raEnabled.value = ra.value.configured ? ra.value.enabled : raEnabled.value
  } catch (e) {
    fail(e)
  }
}

async function savePatch(patch: Partial<ApexState>) {
  try {
    state.value = await putApexState(patch)
    if (patch.language) {
      locale.value = patch.language
      localStorage.setItem('gamebit_lang', patch.language)
    }
    notify(t('Saved to Config/apex.state', 'Guardado en Config/apex.state'))
  } catch (e) {
    fail(e)
  }
}

async function onUploadCheatPack(ev: Event) {
  const f = (ev.target as HTMLInputElement).files?.[0]
  if (!f) return
  try {
    await uploadCheatPack(f)
    cheats.value = await getCheats()
    notify(t('Uploaded Cheats.pack', 'Cheats.pack subido'))
  } catch (e) {
    fail(e)
  }
}

async function onUploadCheatFile(ev: Event) {
  const f = (ev.target as HTMLInputElement).files?.[0]
  if (!f) return
  try {
    await uploadCheatFile(cheatPlatform.value, f.name, f)
    cheats.value = await getCheats()
    notify(t(`Uploaded ${f.name} to Cheats/${cheatPlatform.value}`, `${f.name} subido a Cheats/${cheatPlatform.value}`))
  } catch (e) {
    fail(e)
  }
}

async function onLoginRa() {
  raBusy.value = true
  try {
    const res = await saveRaConfig(
      raShowToken.value && raToken.value.trim()
        ? {
            username: raUsername.value.trim(),
            token: raToken.value.trim(),
            enabled: raEnabled.value,
            badges: true,
          }
        : {
            username: raUsername.value.trim(),
            password: raPassword.value,
            enabled: raEnabled.value,
            badges: true,
          },
    )
    raPassword.value = ''
    raToken.value = ''
    if (typeof res.score === 'number' && typeof res.softcoreScore === 'number') {
      raScoreInfo.value = { score: res.score, softcoreScore: res.softcoreScore }
    }
    await refreshRa()
    notify(
      t(
        `Connected as ${res.username} (password not stored; syncing started).`,
        `Conectado como ${res.username} (contraseña no guardada; sincronización iniciada).`,
      ),
    )
  } catch (e) {
    fail(e)
  } finally {
    raBusy.value = false
  }
}

async function onToggleRaEnabled() {
  if (!ra.value.configured) return
  raBusy.value = true
  try {
    await saveRaConfig({ enabled: raEnabled.value, badges: true })
    await refreshRa()
    notify(
      raEnabled.value
        ? t('RetroAchievements enabled.', 'RetroAchievements activado.')
        : t('RetroAchievements disabled.', 'RetroAchievements desactivado.'),
    )
  } catch (e) {
    fail(e)
  } finally {
    raBusy.value = false
  }
}

async function onLogoutRa() {
  raBusy.value = true
  try {
    await logoutRa()
    raPassword.value = ''
    raToken.value = ''
    raScoreInfo.value = null
    await refreshRa()
    notify(t('Signed out of RetroAchievements.', 'Sesión de RetroAchievements cerrada.'))
  } catch (e) {
    fail(e)
  } finally {
    raBusy.value = false
  }
}

async function onUploadShader(ev: Event) {
  const f = (ev.target as HTMLInputElement).files?.[0]
  if (!f) return
  try {
    await uploadShader(f)
    shaders.value = await getShaders()
    notify(t(`Uploaded shader ${f.name}`, `Shader ${f.name} subido`))
  } catch (e) {
    fail(e)
  }
}

async function onUploadBgm(ev: Event) {
  const f = (ev.target as HTMLInputElement).files?.[0]
  if (!f) return
  try {
    await uploadBgmTrack(f)
    bgmTracks.value = await getBgmTracks()
    notify(t(`Uploaded BGM track ${f.name}`, `Pista ${f.name} subida`))
  } catch (e) {
    fail(e)
  }
}

async function onBackup() {
  try {
    await downloadBackupZip()
    notify(
      t(
        'Downloaded sanitized backup ZIP (credentials excluded).',
        'Copia ZIP descargada (sin credenciales).',
      ),
    )
  } catch (e) {
    fail(e)
  }
}

async function onRestoreBackup(item: SaveBackupItem) {
  try {
    await restoreSaveBackup(item.platform, item.stem)
    notify(t(`Restored ${item.stem}.sav from backup!`, `¡${item.stem}.sav restaurado desde la copia!`))
  } catch (e) {
    fail(e)
  }
}

async function onUploadPatch(ev: Event) {
  const f = (ev.target as HTMLInputElement).files?.[0]
  if (!f) return
  try {
    await uploadPatch(patchPlatform.value, f)
    patches.value = await getPatches()
    notify(t(`Uploaded ${f.name} to Patches/${patchPlatform.value}`, `${f.name} subido a Patches/${patchPlatform.value}`))
  } catch (e) {
    fail(e)
  }
}

onMounted(loadAll)
</script>

<template>
  <div class="mx-auto max-w-[1100px] p-6 space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-4">
      <div>
        <h1 class="text-2xl font-bold tracking-tight">
          {{ t('slot.apex Control Center', 'Centro de Control slot.apex') }}
        </h1>
        <p class="text-sm text-muted-foreground">
          {{
            t(
              'Audio DSP, Power, RetroAchievements, Cheats, Saves, Shaders, BGM & BIOS.',
              'Audio DSP, Energía, RetroAchievements, Trucos, Guardados, Shaders, Música y BIOS.',
            )
          }}
        </p>
      </div>
      <button
        type="button"
        class="inline-flex items-center gap-2 rounded-lg bg-primary px-4 py-2 text-sm font-semibold text-primary-foreground cursor-pointer hover:opacity-90"
        @click="onBackup"
      >
        <Download class="h-4 w-4" /> {{ t('Backup ZIP', 'Copia ZIP') }}
      </button>
    </div>

    <div
      v-if="telemetry && (telemetry.tempC !== null || telemetry.batteryPct !== null)"
      class="flex flex-wrap gap-4 text-xs text-muted-foreground rounded-lg border border-border bg-card px-4 py-2"
    >
      <span v-if="telemetry.tempC !== null">
        H700: <strong>{{ telemetry.tempC.toFixed(1) }}°C</strong>
      </span>
      <span v-if="telemetry.batteryPct !== null">
        {{ t('Battery', 'Batería') }}: <strong>{{ telemetry.batteryPct }}%</strong>
        {{ telemetry.charging ? t('(charging)', '(cargando)') : '' }}
      </span>
      <span v-if="telemetry.powerWatts !== null">
        {{ t('Power', 'Consumo') }}: <strong>{{ telemetry.powerWatts.toFixed(2) }}W</strong>
      </span>
    </div>

    <div class="flex flex-wrap gap-1.5 border-b border-border pb-3">
      <button
        v-for="item in tabs"
        :key="item.id"
        type="button"
        class="inline-flex items-center gap-1.5 rounded-lg px-3.5 py-2 text-sm font-medium cursor-pointer transition-colors"
        :class="tab === item.id ? 'bg-border text-foreground' : 'text-muted-foreground hover:text-foreground'"
        @click="tab = item.id as typeof tab; if (item.id === 'bluetooth') refreshBt()"
      >
        <component :is="item.icon" class="h-4 w-4" /> {{ item.label }}
      </button>
    </div>

    <p v-if="msg" class="text-sm text-emerald-500">{{ msg }}</p>
    <p v-if="err" class="text-sm text-red-500">{{ err }}</p>

    <!-- System & Audio Settings -->
    <div v-if="tab === 'settings' && state" class="grid grid-cols-1 md:grid-cols-2 gap-4">
      <div class="rounded-xl border border-border bg-card p-5 space-y-4">
        <h2 class="font-semibold">{{ t('Performance & Screen', 'Rendimiento y Pantalla') }}</h2>
        <p class="text-xs text-muted-foreground rounded-lg bg-muted/50 px-3 py-2">
          {{
            t(
              '120 Hz / 60 Hz panel refresh is configured directly on the console: Screen → General → Refresh Rate.',
              'La frecuencia 120 Hz / 60 Hz se cambia en la consola: Pantalla → General → Frecuencia.',
            )
          }}
        </p>
        <label class="block text-sm space-y-1">
          <span class="text-muted-foreground">{{ t('Performance Profile', 'Perfil de Rendimiento') }}</span>
          <select
            :value="state.powerProfile === 'performance' ? 'performance' : 'balanced'"
            class="w-full rounded-lg border border-border bg-background px-3 py-2"
            @change="savePatch({ powerProfile: ($event.target as HTMLSelectElement).value as ApexState['powerProfile'] })"
          >
            <option value="balanced">{{ t('Balanced (Auto — recommended)', 'Equilibrado (Auto — recomendado)') }}</option>
            <option value="performance">{{ t('Max Performance', 'Máximo Rendimiento') }}</option>
          </select>
        </label>
        <label class="block text-sm space-y-1">
          <span class="text-muted-foreground">{{ t('Panel Colour Calibration', 'Calibración de Color') }}</span>
          <select
            :value="state.calibrationProfile"
            class="w-full rounded-lg border border-border bg-background px-3 py-2"
            @change="savePatch({ calibrationProfile: ($event.target as HTMLSelectElement).value as ApexState['calibrationProfile'] })"
          >
            <option value="neutral">{{ t('Neutral (Measured LUT)', 'Neutral (LUT medida)') }}</option>
            <option value="warm">{{ t('Warm', 'Cálido') }}</option>
            <option value="vivid">{{ t('Vivid', 'Vívido') }}</option>
            <option value="off">{{ t('Off', 'Desactivado') }}</option>
          </select>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.showHud"
            @change="savePatch({ showHud: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Show FPS HUD (FPS · °C · % · W)', 'Mostrar FPS (°C · % · W)') }}</span>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.sgbPalettes"
            @change="savePatch({ sgbPalettes: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Super Game Boy Palettes (mGBA)', 'Paletas Super Game Boy (mGBA)') }}</span>
        </label>
      </div>

      <div class="rounded-xl border border-border bg-card p-5 space-y-4">
        <h2 class="font-semibold">{{ t('Power Efficiency & Sleep', 'Energía y Suspensión') }}</h2>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.hardwareSleep"
            @change="savePatch({ hardwareSleep: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Hardware Suspend-to-RAM (~2%/hr lid sleep)', 'Suspensión real por tapa (~2%/h)') }}</span>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.quietUnusedUsb"
            @change="savePatch({ quietUnusedUsb: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Quiet Unused USB Controllers', 'Ahorro en controladores USB libres') }}</span>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.idleThrottle"
            @change="savePatch({ idleThrottle: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Shelf Idle GPU Throttling', 'Ahorro GPU en el estante') }}</span>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.ledMode === 'night'"
            @change="savePatch({ ledMode: ($event.target as HTMLInputElement).checked ? 'night' : 'normal' })"
          />
          <span>{{ t('Night Mode LED (turn off green LED)', 'Modo LED nocturno (apagar LED verde)') }}</span>
        </label>
        <label class="block text-sm space-y-1">
          <span class="text-muted-foreground">{{ t('Auto-Dim Screen', 'Atenuar pantalla automáticamente') }}</span>
          <select
            :value="state.autoDimSec"
            class="w-full rounded-lg border border-border bg-background px-3 py-2"
            @change="savePatch({ autoDimSec: Number(($event.target as HTMLSelectElement).value) })"
          >
            <option :value="0">{{ t('Off', 'No') }}</option>
            <option :value="30">30s</option>
            <option :value="60">60s</option>
            <option :value="120">120s</option>
          </select>
        </label>
      </div>

      <div class="rounded-xl border border-border bg-card p-5 space-y-4">
        <h2 class="font-semibold">{{ t('Audio DSP & Haptics', 'Audio DSP y Vibración') }}</h2>
        <label class="block text-sm space-y-1">
          <span class="text-muted-foreground">{{ t('Mono Sound', 'Sonido Mono') }}</span>
          <select
            :value="state.monoMode"
            class="w-full rounded-lg border border-border bg-background px-3 py-2"
            @change="savePatch({ monoMode: ($event.target as HTMLSelectElement).value as ApexState['monoMode'] })"
          >
            <option value="auto">{{ t('Auto (Mono on speaker, Stereo headphones)', 'Auto (Mono altavoz, Estéreo cascos)') }}</option>
            <option value="on">{{ t('Always Mono', 'Siempre Mono') }}</option>
            <option value="off">{{ t('Always Stereo', 'Siempre Estéreo') }}</option>
          </select>
        </label>
        <label class="block text-sm space-y-1">
          <span class="text-muted-foreground">{{ t('Speaker EQ', 'Audio Altavoz') }}</span>
          <select
            :value="state.speakerEq"
            class="w-full rounded-lg border border-border bg-background px-3 py-2"
            @change="savePatch({ speakerEq: ($event.target as HTMLSelectElement).value as ApexState['speakerEq'] })"
          >
            <option value="clarity">{{ t('SP Clarity (recommended)', 'Claridad SP (recomendado)') }}</option>
            <option value="warm">{{ t('Warm', 'Cálido') }}</option>
            <option value="flat">{{ t('Flat', 'Plano') }}</option>
          </select>
        </label>
        <label class="block text-sm space-y-1">
          <span class="text-muted-foreground">{{ t('Volume Boost (soft limiter)', 'Volumen Extra (limitador suave)') }}</span>
          <select
            :value="state.volumeBoost"
            class="w-full rounded-lg border border-border bg-background px-3 py-2"
            @change="savePatch({ volumeBoost: ($event.target as HTMLSelectElement).value as ApexState['volumeBoost'] })"
          >
            <option value="0db">0 dB</option>
            <option value="3db">+3 dB</option>
            <option value="6db">+6 dB</option>
          </select>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.menuHaptics"
            @change="savePatch({ menuHaptics: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Achievement Unlock Haptics', 'Vibración al desbloquear logros') }}</span>
        </label>
      </div>

      <div class="rounded-xl border border-border bg-card p-5 space-y-4">
        <h2 class="font-semibold">{{ t('Rewind, QoL & Language', 'Rebobinado, QoL e Idioma') }}</h2>
        <div class="grid grid-cols-2 gap-3">
          <label class="block text-sm space-y-1">
            <span class="text-muted-foreground">{{ t('Rewind Buffer', 'Búfer Rebobinado') }}</span>
            <select
              :value="state.rewindBufferMb"
              class="w-full rounded-lg border border-border bg-background px-3 py-2"
              @change="savePatch({ rewindBufferMb: Number(($event.target as HTMLSelectElement).value) as 16 | 32 | 64 })"
            >
              <option :value="16">16 MB</option>
              <option :value="32">32 MB</option>
              <option :value="64">64 MB</option>
            </select>
          </label>
          <label class="block text-sm space-y-1">
            <span class="text-muted-foreground">{{ t('Rewind Speed', 'Vel. Rebobinado') }}</span>
            <select
              :value="state.rewindSpeed"
              class="w-full rounded-lg border border-border bg-background px-3 py-2"
              @change="savePatch({ rewindSpeed: ($event.target as HTMLSelectElement).value as ApexState['rewindSpeed'] })"
            >
              <option value="1">1x</option>
              <option value="1.5">1.5x</option>
              <option value="2">2x</option>
            </select>
          </label>
        </div>
        <label class="block text-sm space-y-1">
          <span class="text-muted-foreground">{{ t('Device Language', 'Idioma de la consola') }}</span>
          <select
            :value="state.language"
            class="w-full rounded-lg border border-border bg-background px-3 py-2"
            @change="savePatch({ language: ($event.target as HTMLSelectElement).value as 'en' | 'es' })"
          >
            <option value="en">English</option>
            <option value="es">Español</option>
          </select>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.autoSaveSram"
            @change="savePatch({ autoSaveSram: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Background Auto-Save SRAM (60s)', 'Autoguardado SRAM (60s)') }}</span>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.softPatch"
            @change="savePatch({ softPatch: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('ROM Soft-Patching (.ips / .ups)', 'Parches en memoria (.ips / .ups)') }}</span>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.cleanTitles"
            @change="savePatch({ cleanTitles: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Clean Standardized Titles', 'Títulos limpios') }}</span>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.tiltButtons"
            @change="savePatch({ tiltButtons: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Simulated Tilt (L2/R2)', 'Sensor inclinación (L2/R2)') }}</span>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.cartWear"
            @change="savePatch({ cartWear: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Cartridge Wear Patina (by playtime)', 'Pátina de uso en cartuchos (por horas)') }}</span>
        </label>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            :checked="state.showHidden"
            @change="savePatch({ showHidden: ($event.target as HTMLInputElement).checked })"
          />
          <span>{{ t('Show Hidden Games on Console Shelf', 'Mostrar juegos ocultos en el estante') }}</span>
        </label>
        <label class="block text-sm space-y-1">
          <span class="text-muted-foreground">{{ t('RTC Clock Offset (berries / day-night)', 'Desfase reloj RTC (bayas / día-noche)') }}</span>
          <select
            :value="state.rtcOffsetHours"
            class="w-full rounded-lg border border-border bg-background px-3 py-2"
            @change="savePatch({ rtcOffsetHours: Number(($event.target as HTMLSelectElement).value) })"
          >
            <option v-for="h in [-12, -9, -6, -3, -2, -1, 0, 1, 2, 3, 6, 9, 12]" :key="h" :value="h">
              {{ h === 0 ? t('0 h (Real clock)', '0 h (Hora real)') : `${h > 0 ? '+' : ''}${h} h` }}
            </option>
          </select>
        </label>
      </div>
    </div>

    <!-- RetroAchievements -->
    <div v-if="tab === 'ra'" class="space-y-4">
      <div class="rounded-xl border border-border bg-card p-5 space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 class="font-semibold">
              {{ t('RetroAchievements (Softcore — Rewind Enabled)', 'RetroAchievements (Softcore — Rebobinado activo)') }}
            </h2>
            <p class="text-xs text-muted-foreground">
              {{
                t(
                  'Sign in directly with your retroachievements.org username and password. Your password is exchanged once for an emulator token and never saved.',
                  'Inicia sesión directamente con tu usuario y contraseña de retroachievements.org. La contraseña se cambia por un token seguro y nunca se guarda.',
                )
              }}
            </p>
          </div>
          <span class="text-xs font-semibold px-2.5 py-1 rounded-full" :class="raSyncClass">
            {{
              ra.configured
                ? `${ra.username} · ${raSyncLabel}`
                : t('Not connected', 'No conectado')
            }}
          </span>
        </div>

        <div
          v-if="raScoreInfo"
          class="text-xs rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-emerald-500"
        >
          {{ t('Hardcore', 'Hardcore') }}: <strong>{{ raScoreInfo.score }}</strong> pts · Softcore:
          <strong>{{ raScoreInfo.softcoreScore }}</strong> pts
        </div>

        <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 text-sm">
          <input
            v-model="raUsername"
            :placeholder="t('Username', 'Usuario')"
            autocomplete="username"
            class="rounded-lg border border-border bg-background px-3 py-2"
          />
          <input
            v-if="!raShowToken"
            v-model="raPassword"
            type="password"
            :placeholder="t('Password', 'Contraseña')"
            autocomplete="current-password"
            class="rounded-lg border border-border bg-background px-3 py-2"
            @keyup.enter="onLoginRa"
          />
          <input
            v-else
            v-model="raToken"
            type="password"
            :placeholder="t('Emulator Token', 'Token de emulador')"
            class="rounded-lg border border-border bg-background px-3 py-2"
            @keyup.enter="onLoginRa"
          />
        </div>

        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="flex flex-wrap items-center gap-4 text-sm">
            <label class="flex items-center gap-2 cursor-pointer">
              <input v-model="raEnabled" type="checkbox" @change="onToggleRaEnabled" />
              <span>{{ t('Enabled', 'Activado') }}</span>
            </label>
            <button
              type="button"
              class="text-xs text-muted-foreground underline cursor-pointer hover:text-foreground"
              @click="raShowToken = !raShowToken"
            >
              {{
                raShowToken
                  ? t('Use password instead', 'Usar contraseña')
                  : t('Advanced: use manual token', 'Avanzado: usar token manual')
              }}
            </button>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              class="inline-flex items-center gap-1.5 rounded-lg border border-border px-3 py-2 text-sm cursor-pointer hover:bg-muted"
              @click="refreshRa"
            >
              <RefreshCw class="h-3.5 w-3.5" /> {{ t('Refresh', 'Actualizar') }}
            </button>
            <button
              v-if="ra.configured"
              type="button"
              :disabled="raBusy"
              class="inline-flex items-center gap-1.5 rounded-lg border border-red-500/40 px-3 py-2 text-sm text-red-500 cursor-pointer hover:bg-red-500/10 disabled:opacity-50"
              @click="onLogoutRa"
            >
              <LogOut class="h-3.5 w-3.5" /> {{ t('Sign Out', 'Cerrar sesión') }}
            </button>
            <button
              type="button"
              :disabled="raBusy"
              class="rounded-lg bg-primary px-4 py-2 text-sm font-semibold text-primary-foreground cursor-pointer hover:opacity-90 disabled:opacity-50"
              @click="onLoginRa"
            >
              {{
                raBusy
                  ? t('Signing in…', 'Conectando…')
                  : t('Sign In & Sync', 'Iniciar sesión y sincronizar')
              }}
            </button>
          </div>
        </div>
      </div>

      <div class="rounded-xl border border-border bg-card p-5 space-y-2">
        <h3 class="font-semibold text-sm">
          {{ t(`Cached Games (${ra.cachedGames.length})`, `Juegos en caché (${ra.cachedGames.length})`) }}
        </h3>
        <div v-if="ra.cachedGames.length === 0" class="text-sm text-muted-foreground">
          {{
            t(
              'Once connected on Wi-Fi, your RG SP automatically caches achievements in the background so they work offline.',
              'Al conectar por Wi-Fi, tu RG SP cachea los logros en segundo plano para jugar sin conexión.',
            )
          }}
        </div>
        <div
          v-for="g in ra.cachedGames"
          :key="g.hash"
          class="flex items-center justify-between py-2 border-b border-border/40 last:border-0 text-sm"
        >
          <span class="truncate pr-3">{{ g.title }}</span>
          <span class="text-muted-foreground shrink-0">
            {{ g.earned_count }}/{{ g.total_count }} ({{ g.earned_points }}/{{ g.total_points }} pts)
          </span>
        </div>
      </div>
    </div>

    <!-- Cheats Manager -->
    <div v-if="tab === 'cheats'" class="space-y-4">
      <div class="rounded-xl border border-border bg-card p-5 space-y-4">
        <div class="flex items-center justify-between">
          <div>
            <h2 class="font-semibold">{{ t('Cheats Database (Cheats/Cheats.pack)', 'Base de Trucos (Cheats/Cheats.pack)') }}</h2>
            <p class="text-xs text-muted-foreground">
              {{
                t(
                  'Supports arqGBA, mGBA and custom RetroArch .cht files.',
                  'Compatible con arqGBA, mGBA y archivos .cht de RetroArch.',
                )
              }}
            </p>
          </div>
          <span
            class="text-xs font-semibold px-2.5 py-1 rounded-full"
            :class="cheats.hasPack ? 'bg-emerald-500/15 text-emerald-500' : 'bg-muted text-muted-foreground'"
          >
            {{ cheats.hasPack ? t('Pack Installed', 'Pack instalado') : t('No Pack', 'Sin pack') }}
          </span>
        </div>
        <div class="flex flex-wrap gap-3 text-sm">
          <label class="inline-flex items-center gap-2 rounded-lg border border-border px-3 py-2 cursor-pointer hover:bg-muted">
            {{ t('Upload Cheats.pack', 'Subir Cheats.pack') }}
            <input type="file" accept=".pack" class="hidden" @change="onUploadCheatPack" />
          </label>
          <select v-model="cheatPlatform" class="rounded-lg border border-border bg-background px-3 py-2">
            <option value="GBA">GBA</option>
            <option value="GBC">GBC</option>
            <option value="GB">GB</option>
          </select>
          <label class="inline-flex items-center gap-2 rounded-lg border border-border px-3 py-2 cursor-pointer hover:bg-muted">
            {{ t('Upload .cht file', 'Subir archivo .cht') }}
            <input type="file" accept=".cht" class="hidden" @change="onUploadCheatFile" />
          </label>
        </div>
        <div v-if="cheats.files.length > 0" class="divide-y divide-border/50 text-sm">
          <div v-for="f in cheats.files" :key="`${f.platform}/${f.name}`" class="py-2 flex justify-between">
            <span><strong>{{ f.platform }}</strong> / {{ f.name }}</span>
            <span class="text-muted-foreground">{{ Math.round(f.size / 1024) || 1 }} KB</span>
          </div>
        </div>
      </div>
    </div>

    <!-- Saves & Patches -->
    <div v-if="tab === 'saves'" class="grid grid-cols-1 md:grid-cols-2 gap-4">
      <div class="rounded-xl border border-border bg-card p-5 space-y-3">
        <h2 class="font-semibold">{{ t('Rolling Save Backups (.sav.bak)', 'Copias de Guardados (.sav.bak)') }}</h2>
        <p v-if="backups.length === 0" class="text-xs text-muted-foreground">
          {{ t('No .sav.bak backups created yet.', 'Todavía no hay copias .sav.bak.') }}
        </p>
        <div v-else class="space-y-2 max-h-60 overflow-y-auto text-sm">
          <div
            v-for="bk in backups"
            :key="`${bk.platform}/${bk.stem}`"
            class="flex items-center justify-between gap-2 border-b border-border/50 pb-1.5"
          >
            <span class="truncate">{{ bk.platform }} / {{ bk.stem }}</span>
            <button
              type="button"
              class="text-xs font-semibold text-primary hover:underline cursor-pointer"
              @click="onRestoreBackup(bk)"
            >
              {{ t('Restore', 'Restaurar') }}
            </button>
          </div>
        </div>
      </div>
      <div class="rounded-xl border border-border bg-card p-5 space-y-3">
        <h2 class="font-semibold">{{ t('ROM Soft-Patches (.ips / .ups)', 'Parches en Memoria (.ips / .ups)') }}</h2>
        <div class="flex flex-wrap gap-2 text-sm">
          <select v-model="patchPlatform" class="rounded-lg border border-border bg-background px-2.5 py-1.5">
            <option value="GBA">GBA</option>
            <option value="GBC">GBC</option>
            <option value="GB">GB</option>
          </select>
          <label class="inline-flex items-center gap-2 rounded-lg border border-border px-3 py-1.5 cursor-pointer hover:bg-muted">
            {{ t('Upload .ips / .ups', 'Subir .ips / .ups') }}
            <input type="file" accept=".ips,.ups" class="hidden" @change="onUploadPatch" />
          </label>
        </div>
        <p v-if="patches.length === 0" class="text-xs text-muted-foreground">
          {{
            t(
              'Drop patches in Patches/<GBA|GBC|GB>/ or upload above.',
              'Coloca parches en Patches/<GBA|GBC|GB>/ o súbelos arriba.',
            )
          }}
        </p>
        <ul v-else class="text-xs space-y-1 max-h-48 overflow-y-auto">
          <li v-for="pt in patches" :key="`${pt.platform}/${pt.name}`">
            {{ pt.platform }}/{{ pt.name }} ({{ pt.size }} B)
          </li>
        </ul>
      </div>
    </div>

    <!-- Shaders & BGM -->
    <div v-if="tab === 'media'" class="grid grid-cols-1 md:grid-cols-2 gap-4">
      <div class="rounded-xl border border-border bg-card p-5 space-y-3">
        <h2 class="font-semibold flex items-center gap-2">
          <Wand2 class="h-4 w-4 text-accent" /> {{ t('Custom Shaders (.glsl / .glslp)', 'Shaders personalizados (.glsl / .glslp)') }}
        </h2>
        <p class="text-xs text-muted-foreground">
          {{
            t(
              'Uploaded shaders also appear directly on the console in Screen → GBA / GBC / GB → Shader.',
              'Los shaders subidos también aparecen directamente en la consola en Pantalla → GBA / GBC / GB → Shader.',
            )
          }}
        </p>
        <label v-if="state" class="block text-sm space-y-1">
          <span class="text-muted-foreground">{{ t('Active Custom Shader Override', 'Shader personalizado activo') }}</span>
          <select
            :value="state.customShader"
            class="w-full rounded-lg border border-border bg-background px-3 py-2"
            @change="savePatch({ customShader: ($event.target as HTMLSelectElement).value })"
          >
            <option value="">{{ t('Built-in / Console Selection', 'Integrado / Elegido en consola') }}</option>
            <option v-for="s in shaders" :key="s" :value="s">{{ s }}</option>
          </select>
        </label>
        <label class="inline-flex items-center gap-2 rounded-lg border border-border px-3 py-2 text-sm cursor-pointer hover:bg-muted">
          {{ t('Upload Shader', 'Subir Shader') }}
          <input type="file" accept=".glsl,.glslp" class="hidden" @change="onUploadShader" />
        </label>
        <ul class="text-sm space-y-1">
          <li v-if="shaders.length === 0" class="text-muted-foreground">
            {{ t('No custom shaders uploaded.', 'No hay shaders subidos.') }}
          </li>
          <li v-for="s in shaders" :key="s">{{ s }}</li>
        </ul>
      </div>
      <div class="rounded-xl border border-border bg-card p-5 space-y-3">
        <h2 class="font-semibold flex items-center gap-2">
          <Music class="h-4 w-4 text-accent" /> {{ t('Shelf BGM (.wav)', 'Música del Estante (.wav)') }}
        </h2>
        <div v-if="state" class="space-y-3 rounded-lg border border-border/60 p-3">
          <label class="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              :checked="state.bgmEnabled"
              @change="savePatch({ bgmEnabled: ($event.target as HTMLInputElement).checked })"
            />
            <span>{{ t('Enable Ambient Shelf Music', 'Activar música de fondo en el estante') }}</span>
          </label>
          <label class="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              :checked="state.bgmShuffle"
              @change="savePatch({ bgmShuffle: ($event.target as HTMLInputElement).checked })"
            />
            <span>{{ t('Shuffle Tracks', 'Reproducción aleatoria') }}</span>
          </label>
          <label class="block text-sm space-y-1">
            <span class="text-muted-foreground">
              {{ t('BGM Volume', 'Volumen música') }}: <strong>{{ state.bgmVolume }}%</strong>
            </span>
            <input
              type="range"
              min="5"
              max="100"
              step="5"
              :value="state.bgmVolume"
              class="w-full"
              @change="savePatch({ bgmVolume: Number(($event.target as HTMLInputElement).value) })"
            />
          </label>
        </div>
        <label class="inline-flex items-center gap-2 rounded-lg border border-border px-3 py-2 text-sm cursor-pointer hover:bg-muted">
          {{ t('Upload WAV Track', 'Subir pista WAV') }}
          <input type="file" accept=".wav" class="hidden" @change="onUploadBgm" />
        </label>
        <ul class="text-sm space-y-1">
          <li v-if="bgmTracks.length === 0" class="text-muted-foreground">
            {{ t('No BGM tracks uploaded.', 'No hay pistas de música.') }}
          </li>
          <li v-for="tItem in bgmTracks" :key="tItem.name">
            {{ tItem.name }} ({{ Math.round(tItem.size / 1024) }} KB)
          </li>
        </ul>
      </div>
    </div>

    <!-- Bluetooth -->
    <div v-if="tab === 'bluetooth'" class="space-y-4">
      <div class="rounded-xl border border-border bg-card p-5 space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 class="font-semibold flex items-center gap-2">
              <Bluetooth class="h-4 w-4" />
              {{ t('Bluetooth Audio & Controllers', 'Audio y Mandos Bluetooth') }}
            </h2>
            <p class="text-xs text-muted-foreground mt-0.5">
              {{
                bt.activeAudioName
                  ? t(`Active audio: ${bt.activeAudioName}`, `Audio activo: ${bt.activeAudioName}`)
                  : t('Pair A2DP headphones or Bluetooth gamepads. Radio stays off when disabled.', 'Empareja auriculares A2DP o mandos Bluetooth. La radio permanece apagada si lo desactivas.')
              }}
            </p>
          </div>
          <div class="flex items-center gap-2">
            <span
              class="rounded-full px-2.5 py-0.5 text-xs font-medium"
              :class="bt.busy ? 'bg-sky-500/15 text-sky-500' : bt.powered ? 'bg-emerald-500/15 text-emerald-500' : 'bg-muted text-muted-foreground'"
            >
              {{
                bt.busy
                  ? bt.busy
                  : bt.powered
                    ? t('On', 'Encendido')
                    : t('Off', 'Apagado')
              }}
            </span>
            <button
              class="rounded-lg px-3 py-1.5 text-sm font-medium border border-border hover:bg-muted transition"
              @click="runBt(bt.powered ? 'off' : 'on')"
            >
              {{ bt.powered ? t('Turn Off', 'Apagar') : t('Turn On', 'Encender') }}
            </button>
            <button
              class="rounded-lg px-3 py-1.5 text-sm font-medium border border-border hover:bg-muted transition inline-flex items-center gap-1.5 disabled:opacity-50"
              :disabled="Boolean(bt.busy)"
              @click="runBt('scan')"
            >
              <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': bt.busy === 'scanning' }" />
              {{ t('Scan', 'Buscar') }}
            </button>
          </div>
        </div>
        <div v-if="bt.error" class="rounded-lg bg-red-500/10 text-red-500 px-3 py-2 text-xs">
          {{ bt.error }}
        </div>
        <div class="divide-y divide-border/50">
          <div v-if="bt.devices.length === 0" class="py-4 text-sm text-muted-foreground">
            {{
              bt.powered
                ? t('No devices found yet. Put your headphones or controller in pairing mode and press Scan.', 'No se han encontrado dispositivos aún. Pon tus auriculares o mando en modo emparejamiento y pulsa Buscar.')
                : t('Turn on Bluetooth to scan and connect devices.', 'Enciende Bluetooth para buscar y conectar dispositivos.')
            }}
          </div>
          <div
            v-for="d in bt.devices"
            :key="d.mac"
            class="py-3 flex flex-wrap items-center justify-between gap-3 text-sm"
          >
            <div class="flex items-center gap-3">
              <Headphones v-if="d.kind === 'audio'" class="h-4 w-4 text-muted-foreground" />
              <Gamepad2 v-else-if="d.kind === 'controller'" class="h-4 w-4 text-muted-foreground" />
              <Bluetooth v-else class="h-4 w-4 text-muted-foreground" />
              <div>
                <div class="font-medium">{{ d.name }}</div>
                <div class="text-xs text-muted-foreground font-mono">{{ d.mac }}</div>
              </div>
            </div>
            <div class="flex items-center gap-2">
              <span
                v-if="d.connected"
                class="rounded-full bg-emerald-500/15 text-emerald-500 px-2 py-0.5 text-xs font-medium"
              >
                {{ t('Connected', 'Conectado') }}
              </span>
              <span
                v-else-if="d.paired"
                class="rounded-full bg-muted text-muted-foreground px-2 py-0.5 text-xs font-medium"
              >
                {{ t('Paired', 'Guardado') }}
              </span>
              <button
                v-if="d.connected"
                class="rounded-lg px-2.5 py-1 text-xs border border-border hover:bg-muted transition"
                @click="runBt('disconnect', d.mac)"
              >
                {{ t('Disconnect', 'Desconectar') }}
              </button>
              <button
                v-else-if="d.paired"
                class="rounded-lg px-2.5 py-1 text-xs border border-border hover:bg-muted transition"
                @click="runBt('connect', d.mac)"
              >
                {{ t('Connect', 'Conectar') }}
              </button>
              <button
                v-else
                class="rounded-lg px-2.5 py-1 text-xs border border-border hover:bg-muted transition"
                @click="runBt('pair', d.mac)"
              >
                {{ t('Pair', 'Emparejar') }}
              </button>
              <button
                v-if="d.paired || d.connected"
                class="rounded-lg p-1.5 text-muted-foreground hover:text-red-500 hover:bg-red-500/10 transition"
                :title="t('Forget', 'Olvidar')"
                @click="runBt('forget', d.mac)"
              >
                <Trash2 class="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- BIOS -->
    <div v-if="tab === 'bios'" class="rounded-xl border border-border bg-card p-5 divide-y divide-border/50">
      <div v-for="b in bios" :key="b.id" class="py-3 flex items-center justify-between gap-4 text-sm">
        <div>
          <div class="font-semibold">{{ b.system }} — <code>{{ b.filename }}</code></div>
          <div class="text-xs text-muted-foreground">{{ b.note }} · MD5: <code>{{ b.expectedMd5 }}</code></div>
        </div>
        <span
          class="inline-flex items-center gap-1.5 font-semibold"
          :class="b.present && b.validSize ? 'text-emerald-500' : 'text-amber-500'"
        >
          <CheckCircle2 v-if="b.present && b.validSize" class="h-4 w-4" />
          <XCircle v-else class="h-4 w-4" />
          {{
            b.present
              ? b.validSize
                ? 'OK'
                : t(`Size mismatch (${b.size}B)`, `Tamaño distinto (${b.size}B)`)
              : t('Missing', 'Falta')
          }}
        </span>
      </div>
    </div>

    <!-- Playtime -->
    <div v-if="tab === 'playtime'" class="rounded-xl border border-border bg-card p-5 divide-y divide-border/50">
      <div v-if="playtime.length === 0" class="text-sm text-muted-foreground">
        {{ t('No playtime recorded yet.', 'Aún no hay tiempo registrado.') }}
      </div>
      <div
        v-for="p in playtime"
        :key="`${p.platform}/${p.stem}`"
        class="py-2.5 flex items-center justify-between text-sm"
      >
        <span><strong>{{ p.platform }}</strong> · {{ p.stem }}</span>
        <span class="text-muted-foreground">
          {{ p.formatted }} ({{ p.sessions }} {{ t('sessions', 'sesiones') }})
        </span>
      </div>
    </div>
  </div>
</template>

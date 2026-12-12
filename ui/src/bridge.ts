import { Channel, invoke } from '@tauri-apps/api/core';
import type { LocalLink, LocalReport, Reading, RegionalReport } from './ping';
import type { Analysis, Batch, Bootstrap, Diff, History, Plan, Selection, Settings, Step } from './model';

export async function bootstrap() { return invoke<Bootstrap>('bootstrap'); }
export async function analyze(progress: (step: Step) => void) {
  const onProgress = new Channel<Step>();
  onProgress.onmessage = progress;
  return invoke<{ analysis: Analysis; diff?: Diff }>('analyze_pc', { onProgress });
}
export async function saveSettings(settings: Settings) {
  return invoke<Settings>('save_settings', { settings });
}
export async function previewApply(ids: string[], bulk: boolean, options: Selection) {
  return invoke<Plan>('preview_apply', { ids, bulk, options });
}
export async function previewRevert(id: string | null) {
  return invoke<Plan>('preview_revert', { id });
}
export async function execute(plan: Plan, ids: string[], confirmDrift: boolean, progress: (id: string) => void) {
  const onProgress = new Channel<string>();
  onProgress.onmessage = progress;
  return invoke<{ batch: Batch; analysis?: Analysis }>('execute_plan', { token: plan.token, ids, confirmDrift, onProgress });
}
export async function history() { return invoke<History>('get_history'); }
export async function exportReport() { return invoke<boolean>('export_report'); }

export async function measureEpic(progress: (reading: Reading) => void) {
  const onReading = new Channel<Reading>();
  onReading.onmessage = progress;
  return invoke<RegionalReport>('measure_epic', { onReading });
}
export async function measureLocal(progress: (link: LocalLink | null) => void) {
  const onLink = new Channel<LocalLink | null>();
  onLink.onmessage = progress;
  return invoke<LocalReport>('measure_local', { onLink });
}

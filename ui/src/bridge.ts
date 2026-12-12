import { Channel, invoke } from '@tauri-apps/api/core';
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
export async function openSource(id: string, index: number) { return invoke<void>('open_source', { id, index }); }
export async function openData() { return invoke<void>('open_data'); }

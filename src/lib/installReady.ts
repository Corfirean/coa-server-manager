export interface InstallReadyInput {
  preOk: boolean;
  docker: boolean;
  dockerProblem: string | null | undefined;
  gameData: string;
  pkg: string;
  hasRequirements: boolean;
}

/** Whether the Install button may be pressed on the New Server screen. */
export function canStartInstall(input: InstallReadyInput): boolean {
  if (!input.preOk) return false;
  if (!input.docker) return true;
  if (input.dockerProblem) return false;
  if (!input.gameData.trim()) return false;
  return input.pkg.trim().length > 0 || input.hasRequirements;
}

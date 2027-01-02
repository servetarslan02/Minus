import { useSessionCrud } from "./useSessionCrud.js";
import { useMessageActions } from "../chat/useMessageActions.js";
import { useModelControl } from "../engine/useModelControl.js";

export function useSessionActions(params) {
  const crud = useSessionCrud(params);
  const msgActions = useMessageActions(params);
  const modelCtrl = useModelControl(params);
  return { ...crud, ...msgActions, ...modelCtrl };
}
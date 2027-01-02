import { useStudioSkillsMemory } from "./useStudioSkillsMemory.js";
import { useStudioNotesSystem } from "./useStudioNotesSystem.js";

export function useStudioKnowledge(params) {
  const sm = useStudioSkillsMemory(params);
  const ns = useStudioNotesSystem(params);
  return { ...sm, ...ns };
}
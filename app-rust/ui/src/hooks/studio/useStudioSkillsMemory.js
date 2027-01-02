import { useStudioMemory } from './useStudioMemory.js';
import { useStudioSkills } from './useStudioSkills.js';

export function useStudioSkillsMemory({ setBusy, toast, confirmAction }) {
  const {
    skills, selectedSkill, setSelectedSkill, skillContent, setSkillContent, selectedSkills,
    setSelectedSkills, creatingSkill, setCreatingSkill, newSkillForm, setNewSkillForm, loadSkills,
    createSkill, saveSkill, deleteSkill, bulkDeleteSkills,
  } = useStudioSkills({ setBusy, toast, confirmAction });

  const {
    memData, memList, memCategories, memQ, setMemQ, memCat, setMemCat, memArchived, setMemArchived,
    selectedMems, setSelectedMems, newMem, setNewMem, loadMemory, addMemory, delMemory, archiveMemory,
    bulkDeleteMems, backupMemory, pruneMemory,
  } = useStudioMemory({ setBusy, toast, confirmAction });
  return {
    skills, selectedSkill, setSelectedSkill, skillContent, setSkillContent,
    selectedSkills, setSelectedSkills, creatingSkill, setCreatingSkill, newSkillForm, setNewSkillForm,
    memData, memList, memCategories, memQ, setMemQ, memCat, setMemCat, memArchived, setMemArchived,
    selectedMems, setSelectedMems, newMem, setNewMem,
    loadSkills, createSkill, saveSkill, deleteSkill, bulkDeleteSkills,
    loadMemory, addMemory, delMemory, archiveMemory, bulkDeleteMems, backupMemory, pruneMemory,
  };
}

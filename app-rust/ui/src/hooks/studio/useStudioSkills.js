import { useState } from 'react';
import { api } from '../../api.js';
import { useSkillEditing } from './useSkillEditing.js';
import { useSkillDeletion } from './useSkillDeletion.js';

// Stüdyonun beceriler sayfası.
export function useStudioSkills({ setBusy, toast, confirmAction }) {
  const [skills, setSkills] = useState([]);
  const [selectedSkill, setSelectedSkill] = useState(null);
  const [skillContent, setSkillContent] = useState("");
  const [selectedSkills, setSelectedSkills] = useState([]);
  const [creatingSkill, setCreatingSkill] = useState(false);
  const [newSkillForm, setNewSkillForm] = useState({ name: "", description: "", body: "" });

  // MEMORY
  const loadSkills = async (announce = false) => {
    setBusy("skills", true);
    try {
      const d = await api("/api/skills");
      const list = d.skills || [];
      setSkills(list);
      setSelectedSkills((prev) => prev.filter((n) => list.some((s) => s.name === n)));
      setSelectedSkill((prev) => {
        if (!prev) return null;
        return list.find((s) => s.name === prev.name) || null;
      });
      if (announce) toast(`${list.length} beceri bulundu.`);
      return list;
    } catch (e) {
      toast(e.message, "err");
      return [];
    } finally {
      setBusy("skills", false);
    }
  };

  const { createSkill, saveSkill } = useSkillEditing({
    newSkillForm, toast, skills, confirmAction, setBusy, setCreatingSkill, setNewSkillForm, loadSkills,
    setSelectedSkill, setSkillContent, selectedSkill, skillContent,
  });

  const { deleteSkill, bulkDeleteSkills } = useSkillDeletion({
    confirmAction, toast, selectedSkill, setSelectedSkill, setSelectedSkills, loadSkills, selectedSkills,
    setBusy,
  });
  return {
    skills, selectedSkill, setSelectedSkill, skillContent, setSkillContent, selectedSkills,
    setSelectedSkills, creatingSkill, setCreatingSkill, newSkillForm, setNewSkillForm, loadSkills,
    createSkill, saveSkill, deleteSkill, bulkDeleteSkills,
  };
}

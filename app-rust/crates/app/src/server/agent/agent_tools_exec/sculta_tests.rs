use super::*;

#[test]
fn plain_model_names_land_in_the_chat_folder() {
    let (state, _dir) = crate::server::tests::make_test_state("sculta_klasor");
    let sid = "sculta-sohbeti";
    let folder = session_workspace(&state, Some(sid));
    let full = env::temp_dir().join("yol.png").display().to_string();
    let args = sculta_files_in_chat(&state, Some(sid), json!({ "code": "x", "out": ["kutu.glb", full.clone()], "path": "a.stl", "scene": true }));
    assert!(Path::new(args["out"][0].as_str().unwrap()).starts_with(&folder) && Path::new(args["path"].as_str().unwrap()).starts_with(&folder), "{args}");
    assert!(args["out"][1] == full.as_str() && args["scene"] == true && args["code"] == "x");
}

//! Projeyi kendi derleyicisiyle denetleme izni. İzni yalnız kullanıcı verir; model aracı değildir.

use super::*;
use minus_tools::{compiler_trust, project_check::project_of};

pub(super) async fn api_compiler_trust_get(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({ "ok": true, "projects": compiler_trust::allowed(&state.paths.data_dir) }))
}

/// `path`: proje klasörü ya da projedeki bir kod dosyası.
pub(super) async fn api_compiler_trust_post(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let refuse = |error: &str| (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": error }))).into_response();
    let (path, Some(allow)) = (PathBuf::from(body["path"].as_str().unwrap_or("").trim()), body["allowed"].as_bool()) else {
        return refuse("allowed true ya da false olmalı.");
    };
    if !path.is_absolute() {
        return refuse("path tam yol olmalı.");
    }
    // Silinmiş projenin izni de geri alınabilmeli.
    let project = if path.is_file() { project_of(&path) } else { (!allow || path.is_dir()).then_some(path) };
    let Some(project) = project else {
        return refuse("Bu yolda derlenebilir bir proje yok.");
    };
    match compiler_trust::set(&state.paths.data_dir, &project, allow) {
        Ok(projects) => Json(json!({ "ok": true, "project": project, "projects": projects })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": format!("İzin yazılamadı: {e}") }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_user_allows_and_takes_back_a_project() {
        let (state, dir) = crate::server::tests::make_test_state("derleme_izni");
        let project = dir.join("proje");
        fs::create_dir_all(project.join("src")).unwrap();
        fs::write(project.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        fs::write(project.join("src/lib.rs"), "").unwrap();
        let post = |body: Value| api_compiler_trust_post(State(state.clone()), Json(body));
        for bad in [json!({ "path": project }), json!({ "path": "src", "allowed": true }), json!({ "path": project.join("yok"), "allowed": true })] {
            assert_eq!(post(bad).await.status(), StatusCode::BAD_REQUEST);
        }
        assert_eq!(api_compiler_trust_get(State(state.clone())).await.0["projects"], json!([]));
        assert_eq!(post(json!({ "path": project.join("src/lib.rs"), "allowed": true })).await.status(), StatusCode::OK);
        assert_eq!(api_compiler_trust_get(State(state.clone())).await.0["projects"], json!([project]));
        assert_eq!(post(json!({ "path": project, "allowed": false })).await.status(), StatusCode::OK);
        assert_eq!(api_compiler_trust_get(State(state.clone())).await.0["projects"], json!([]));
        let _ = fs::remove_dir_all(dir);
    }
}

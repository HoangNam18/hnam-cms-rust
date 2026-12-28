use axum::{
    Json,
    extract::Request,
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use crate::content::review_notes;

use super::{Admin, decode, failure, response_error, run};

pub(super) async fn dispatch(
    admin: &Admin,
    slug: String,
    id: Option<&String>,
    token: String,
    request: Request,
) -> Response {
    let Some(id) = id
        .and_then(|id| id.parse::<i64>().ok())
        .filter(|id| *id > 0)
    else {
        return failure(StatusCode::BAD_REQUEST, "invalid_input");
    };
    if request.method() != Method::POST {
        return match run(admin, move |db| review_notes::list(db, &slug, id)).await {
            Ok(notes) => Json(notes).into_response(),
            Err(error) => response_error(error),
        };
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Input {
        text: String,
    }
    let input: Input = match decode(request, 8 << 10).await {
        Ok(input) => input,
        Err(error) => return error,
    };
    match run(admin, move |db| {
        review_notes::add(db, &slug, id, &token, &input.text)
    })
    .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => response_error(error),
    }
}

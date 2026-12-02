use axum::extract::Request;
use yav::prelude::*;

use crate::components::{StackSpecs, StackSpecsProps};
use crate::layouts::*;

pub async fn about(_req: Request) -> yav::server::HtmlPage {
    let page = rsx! {
        <AppLayout>
            <StackSpecs title="02 / Architecture" />
        </AppLayout>
    };

    yav::server::HtmlPage::new(page)
        .title("Architecture — Yav")
        .favicon("/public/favicon.svg")
}

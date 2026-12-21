mod converter;
mod hero;
mod icons;
mod info;
mod queue;
mod viewer;

use leptos::prelude::*;

use crate::state::Batch;
use converter::ConverterSection;
use info::{Faq, Footer, FormatFinder, Privacy};

#[component]
pub fn App() -> impl IntoView {
    provide_context(Batch::new());

    view! {
        <ConverterSection>
            <FormatFinder/>
            <Privacy/>
            <Faq/>
            <Footer/>
        </ConverterSection>
    }
}

mod converter;
mod hero;
mod icons;
mod info;
mod queue;
mod viewer;

use leptos::prelude::*;

use crate::shapes::polygon;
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

/// A format's outline as a solid shape. Changing the format morphs it.
#[component]
pub fn Shape(
    #[prop(into)] ext: Signal<String>,
    #[prop(optional, into)] class: Signal<String>,
) -> impl IntoView {
    view! {
        <span
            class=move || format!("shape {}", class.get())
            style=move || format!("clip-path:{}", ext.with(|e| polygon(e)))
            aria-hidden="true"
        ></span>
    }
}

use leptos::prelude::*;

#[component]
pub fn App() -> impl IntoView {
    view! {
        <html>
            <head>
                <title>My Leptos App</title>
            </head>
            <body>
                <p>"Hello, world!"</p>
                // The braces are required: Leptos inserts fully static markup using `innerHTML`, and
                // browsers don't execute scripts inserted that way.
                <script type="module" src={"script.mjs"}></script>
            </body>
        </html>
    }
}

fn main() {
    mount_to_body(|| view! { <App/> });
}

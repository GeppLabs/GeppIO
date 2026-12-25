//! What the crate that the parts of the interface share gives this crate's tests: a language for
//! each thread, and answers to the questions, which never open a window.
use gpui::TestAppContext;

use geppio_app_core::questions::{ask, test_dialogs};
use geppio_core::document::dialogs;
use geppio_i18n::Locale;

use crate::i18n;

/// The tests run side by side, some in English: one that set the language of all would change the
/// texts of the others.
#[test]
fn this_crates_tests_have_a_language_per_thread() {
    for (here, there) in [(Locale::En, Locale::PtBr), (Locale::PtBr, Locale::En)] {
        i18n::preset(here);
        let mine = i18n::current();
        let other = std::thread::spawn(move || {
            i18n::preset(there);
            i18n::current()
        });
        let other = other.join().expect("the other thread sets its language");
        assert_ne!(other, mine);
        assert_eq!(i18n::current(), mine);
    }
}

#[gpui::test]
async fn a_question_in_a_test_never_opens_a_window(cx: &mut TestAppContext) {
    let question = dialogs::reload();
    let (title, cancel) = (question.title, question.cancel);
    let mut cx = cx.to_async();
    assert_eq!(
        ask(&mut cx, None, question).await,
        cancel,
        "its cancel, unless one is chosen"
    );
    test_dialogs::answer_with(Some(1));
    assert_ne!(cancel, 1);
    assert_eq!(ask(&mut cx, None, dialogs::reload()).await, 1);
    test_dialogs::answer_with(None);
    assert_eq!(test_dialogs::asked(), [title, title]);
}

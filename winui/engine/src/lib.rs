pub mod board {
    use super::store as pulse_ui;
    include!(r"..\..\..\src\board.rs");
}

#[path = r"..\..\..\src\git.rs"]
pub mod git;
#[path = r"..\..\..\src\report.rs"]
pub mod report;
pub mod store;
#[path = r"..\..\..\src\tasks.rs"]
pub mod tasks;

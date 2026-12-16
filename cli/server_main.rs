fn main() {
    std::process::exit(mash_model::platform::with_main_stack(|| {
        mash_server::main_entry(env!("MASH_BUILD_REVISION"))
    }));
}

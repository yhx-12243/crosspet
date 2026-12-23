#![feature(
    // addr_parse_ascii,
    adt_const_params,
    alloc_io,
    // allocator_ext,
    // allocator_internals,
    ascii_char,
    // ascii_char_variants,
    // associated_type_defaults,
    // async_for_loop,
    // async_iterator,
    // byte_str,
    // char_is_xid,
    // clone_from_ref,
    // const_array,
    const_clone,
    // const_cmp,
    // const_convert,
    const_default,
    // const_format_args,
    // const_index,
    // const_option_ops,
    // const_result_trait_fn,
    // const_slice_make_iter,
    const_trait_impl,
    const_try,
    // core_intrinsics,
    core_io,
    core_io_borrowed_buf,
    core_io_internals,
    // coroutine_clone,
    // coroutine_trait,
    // coroutines,
    // cow_is_borrowed,
    // default_field_values,
    // deref_patterns,
    derive_const,
    // derive_from,
    dir_entry_ext2,
    duration_constructors,
    ergonomic_clones,
    error_type_id,
    // exact_div,
    // exact_size_is_empty,
    // exhaustive_patterns,
    // exit_status_error,
    // f128,
    // file_buffered,
    // fmt_arguments_from_str,
    // fmt_helpers_for_derive,
    // fmt_internals,
    fn_traits,
    // format_args_nl,
    formatting_options,
    fs_home_dirs,
    // future_join,
    gen_blocks,
    // get_mut_unchecked,
    // guard_patterns,
    // half_open_range_patterns_in_slices,
    hasher_prefixfree_extras,
    hashmap_internals,
    impl_trait_in_assoc_type,
    // impl_trait_in_bindings,
    // integer_cast_extras,
    integer_casts,
    // io_const_error,
    // io_const_error_internals,
    // io_error_more,
    // ip_as_octets,
    is_ok_err_or,
    // iter_array_chunks,
    // iter_collect_into,
    // iter_from_coroutine,
    // iter_next_chunk,
    // iter_partition_in_place,
    libstd_sys_internals,
    // likely_unlikely,
    // link_llvm_intrinsics,
    // map_try_insert,
    // maybe_uninit_array_assume_init,
    // maybe_uninit_fill,
    min_specialization,
    // move_expr,
    // negative_impls,
    // never_patterns,
    once_lazy_lock_get_unchecked,
    os_str_slice,
    // os_string_truncate,
    // pattern,
    // pattern_types,
    // pattern_type_range_trait,
    // postfix_match,
    // ptr_cast_array,
    ptr_metadata,
    read_buf,
    // rustc_attrs,
    // setgroups,
    // slice_index_methods,
    slice_partial_sort_unstable,
    // slice_ptr_get,
    // slice_range,
    // sliceindex_wrappers,
    // stmt_expr_attributes,
    // str_internals,
    // super_let,
    // sync_unsafe_cell,
    // temporary_niche_types,
    // thin_box,
    // trait_alias,
    // transmutability,
    // try_blocks,
    // try_blocks_heterogeneous,
    try_trait_v2,
    // try_trait_v2_residual,
    // type_ascription,
    unboxed_closures,
    // unix_send_signal,
    // unsafe_binders,
    // unsize,
    unsized_const_params,
    // yeet_expr,
    yield_expr,
)]
#![allow(confusable_idents)]

mod api;
mod libs;

fn main() -> core::io::Result<()> {
    use axum::{Router, extract::DefaultBodyLimit, routing::post_service};
    use hyper::server::conn;
    use hyper_util::rt::TokioIo;
    use tokio::net::UnixListener;

    use libs::request::RouterService;

    libs::logger::init();

    let mut sock_path = std::env::home_dir().unwrap();
    sock_path.push(".crosspet/relay.sock");

    libs::dir::init({
        let o = sock_path.as_os_str();
        std::path::Path::new(o.slice_encoded_bytes(..o.len() - 10))
    });

    if std::env::args_os().nth(1).is_some() {
        api::chrome::main();
        return Ok(());
    }

    let mcp = api::mcp::router();
    let mut app: Router = Router::new()
        .nest("/crosspet", api::http::router())
        .route("/mcp", post_service(mcp.use))
        .route("/crosspet-mcp", post_service(mcp));

    app = app.layer(DefaultBodyLimit::disable());

    if let Err(err) = std::fs::remove_file(&sock_path) && err.kind() != core::io::ErrorKind::NotFound {
        return Err(err);
    }

    let mut http_builder = conn::http1::Builder::new();
    http_builder.auto_date_header(false);

    let fut = async {
        let listener = UnixListener::bind(&sock_path)?;

        loop {
            let socket = match listener.accept().await {
                Ok((socket, _)) => socket,
                Err(e) => {
                    tracing::warn!("server accept error: {e:?}");
                    continue;
                }
            };

            tokio::spawn(
                http_builder
                    .serve_connection(TokioIo::new(socket), RouterService(app.use))
                    .with_upgrades(),
            );
        }
    };

    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(fut)
}

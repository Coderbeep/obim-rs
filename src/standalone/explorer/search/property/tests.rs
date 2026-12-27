use super::*;
use std::cell::RefCell;

fn text(value: &str) -> FrontmatterValue {
    FrontmatterValue::String {
        value: value.to_owned(),
        multiline: false,
    }
}

fn list(items: Vec<FrontmatterValue>) -> FrontmatterValue {
    FrontmatterValue::List(items)
}

fn date(source: &str, date_only: bool) -> FrontmatterValue {
    FrontmatterValue::Date {
        source: source.to_owned(),
        date_only,
    }
}

fn prop(key: &str, value: FrontmatterValue) -> ParsedProperty {
    ParsedProperty {
        key: key.to_owned(),
        value,
    }
}

fn valid(properties: Vec<ParsedProperty>) -> ParsedFrontmatter {
    ParsedFrontmatter::Valid(properties)
}

fn observation(key: &str, field_type: FieldType, count: usize) -> FieldObservation {
    FieldObservation {
        key: key.to_owned(),
        field_type,
        count,
    }
}

fn file(path: &str) -> IndexedFile {
    IndexedFile::from_path(PathBuf::from(path))
}

fn fixture(path: &str, properties: Vec<ParsedProperty>) -> (IndexedFile, NoteProperties) {
    (file(path), NoteProperties::from_properties(&properties))
}

fn query_page(
    fixtures: &[(IndexedFile, NoteProperties)],
    calls: &RefCell<Vec<PropertyPageRequest>>,
    request: &PropertyPageRequest,
) -> Vec<PropertyMatch> {
    calls.borrow_mut().push(request.clone());
    let query = request.query();
    fixtures
        .iter()
        .filter_map(|(file, properties)| {
            let values = properties.match_query(&query)?;
            Some(PropertyMatch {
                file: file.clone(),
                values,
            })
        })
        .skip(request.offset)
        .take(request.limit)
        .collect()
}

#[test]
fn field_overlay_replaces_indexed_types_and_removes_invalid_and_plain_text_buffers() {
    let path = Path::new("/notes/Open.md");
    let observations = current_workspace_frontmatter_fields(
        &[OpenBuffer::new(
            path,
            "live",
            valid(vec![
                prop("Author", list(vec![text("Ada")])),
                prop("author", text("Grace")),
            ]),
        )],
        || {
            vec![
                observation("Author", FieldType::Text, 1),
                observation("author", FieldType::Text, 1),
            ]
        },
        |paths| {
            assert_eq!(paths, &[path]);
            vec![IndexedFieldSet {
                path: path.to_path_buf(),
                observations: vec![
                    observation("Author", FieldType::Text, 1),
                    observation("author", FieldType::Text, 1),
                ],
            }]
        },
    );
    assert_eq!(
        observations,
        vec![
            observation("Author", FieldType::List, 1),
            observation("author", FieldType::Text, 1),
        ]
    );

    let observations = current_workspace_frontmatter_fields(
        &[OpenBuffer::new(
            path,
            "---\nbroken",
            ParsedFrontmatter::Invalid,
        )],
        || vec![observation("Author", FieldType::Text, 1)],
        |paths| {
            vec![IndexedFieldSet {
                path: paths[0].to_path_buf(),
                observations: vec![observation("Author", FieldType::Text, 1)],
            }]
        },
    );
    assert!(observations.is_empty());

    let text_path = Path::new("/notes/Fake.txt");
    let observations = current_workspace_frontmatter_fields(
        &[OpenBuffer::new(
            text_path,
            "---\nAuthor: Wrong\n---\n",
            valid(vec![prop("Author", text("Wrong"))]),
        )],
        || vec![observation("Author", FieldType::Text, 1)],
        |paths| {
            assert!(paths.is_empty());
            Vec::new()
        },
    );
    assert_eq!(
        observations,
        vec![observation("Author", FieldType::Text, 1)]
    );
}

#[test]
fn field_overlay_reads_indexed_fields_in_batches_of_100_without_duplicate_paths() {
    let paths: Vec<PathBuf> = (0..205)
        .map(|index| PathBuf::from(format!("/notes/{index}.md")))
        .collect();
    let buffers: Vec<OpenBuffer<'_>> = paths
        .iter()
        .map(|path| OpenBuffer::new(path, "", valid(vec![prop("Author", text("Ada"))])))
        .collect();
    let mut batches = Vec::new();
    let observations = current_workspace_frontmatter_fields(
        &buffers,
        || vec![observation("Author", FieldType::Text, 205)],
        |batch| {
            batches.push(batch.len());
            batch
                .iter()
                .map(|path| IndexedFieldSet {
                    path: path.to_path_buf(),
                    observations: vec![observation("Author", FieldType::Text, 1)],
                })
                .collect()
        },
    );
    assert_eq!(batches, [100, 100, 5]);
    assert_eq!(
        observations,
        vec![observation("Author", FieldType::Text, 205)]
    );
}

#[test]
fn field_options_keep_exact_authored_keys_and_ambiguous_types_fall_back_to_text() {
    let options = workspace_field_options(&[
        observation("Author", FieldType::List, 1),
        observation("author", FieldType::Text, 1),
        observation("Tags", FieldType::Unsupported, 1),
        observation("Mixed", FieldType::Text, 2),
        observation("Mixed", FieldType::Number, 1),
        observation("Due", FieldType::Date, 1),
        observation("Seen", FieldType::DateTime, 1),
        observation("Checked", FieldType::Boolean, 1),
        observation("AUTHOR", FieldType::Text, 1),
    ]);
    assert_eq!(
        options,
        vec![
            FieldOption {
                key: "Author".into(),
                field_type: FieldType::List,
            },
            FieldOption {
                key: "author".into(),
                field_type: FieldType::Text,
            },
            FieldOption {
                key: "Tags".into(),
                field_type: FieldType::Text,
            },
            FieldOption {
                key: "Mixed".into(),
                field_type: FieldType::Text,
            },
            FieldOption {
                key: "Due".into(),
                field_type: FieldType::Date,
            },
            FieldOption {
                key: "Seen".into(),
                field_type: FieldType::DateTime,
            },
            FieldOption {
                key: "Checked".into(),
                field_type: FieldType::Boolean,
            },
            FieldOption {
                key: "AUTHOR".into(),
                field_type: FieldType::Text,
            },
        ]
    );
}

#[test]
fn suggestions_replace_stale_deleted_and_invalid_indexed_values_and_include_unindexed_drafts() {
    let fixtures = vec![
        fixture("/notes/Disk.md", vec![prop("Author", text("Ada"))]),
        fixture("/notes/Edited.md", vec![prop("Author", text("stale"))]),
        fixture("/notes/Deleted.md", vec![prop("Author", text("deleted"))]),
        fixture("/notes/Invalid.md", vec![prop("Author", text("invalid"))]),
    ];
    let edited = Path::new("/notes/Edited.md");
    let deleted = Path::new("/notes/Deleted.md");
    let invalid = Path::new("/notes/Invalid.md");
    let draft = Path::new("/notes/Draft.md");
    let lower = Path::new("/notes/Lower.md");
    let buffers = vec![
        OpenBuffer::new(edited, "", valid(vec![prop("Author", text("  Grace  "))])),
        OpenBuffer::new(deleted, "", valid(vec![prop("Title", text("No author"))])),
        OpenBuffer::new(invalid, "", ParsedFrontmatter::Invalid),
        OpenBuffer::new(
            draft,
            "",
            valid(vec![prop("Author", list(vec![text("Lin"), text("Kai")]))]),
        ),
        OpenBuffer::new(lower, "", valid(vec![prop("author", text("Ignored"))])),
    ];
    let calls = RefCell::new(Vec::new());
    let query = PropertyQuery::key("Author");
    let values = current_workspace_property_suggestions(&query, &buffers, &[], |request| {
        query_page(&fixtures, &calls, request)
    });
    assert_eq!(values, ["Ada", "Grace", "Kai", "Lin"]);
    let calls = calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0],
        PropertyPageRequest {
            key: "Author".into(),
            value: None,
            scalar_only: false,
            limit: 100,
            offset: 0,
        }
    );

    // A stale indexed value that matched the query is removed when the live
    // buffer no longer satisfies that value.
    let calls = RefCell::new(Vec::new());
    let query = PropertyQuery::key("Author").with_value(Scalar::string("stale"));
    let values = current_workspace_property_suggestions(&query, &buffers, &[], |request| {
        query_page(&fixtures, &calls, request)
    });
    assert!(values.is_empty());
}

#[test]
fn suggestions_keep_exact_key_collisions_lists_dates_and_stable_dedupe() {
    let fixtures = vec![(
        file("/notes/Colliding.md"),
        NoteProperties::from_properties(&[
            prop("Author", list(vec![text("Ada"), text("Grace")])),
            prop("author", text("Lin")),
            prop("Tags", list(vec![text("one"), text("two")])),
            prop("published", date("2026-07-14T00:00:00+02:00", false)),
            prop("completed", FrontmatterValue::Boolean(false)),
            prop("priority", FrontmatterValue::Number(3.0)),
            prop("empty", FrontmatterValue::Null),
        ]),
    )];
    let calls = RefCell::new(Vec::new());

    let values = current_workspace_property_suggestions(
        &PropertyQuery::key("author"),
        &[],
        &[],
        |request| query_page(&fixtures, &calls, request),
    );
    assert_eq!(values, ["Lin"]);

    let values = current_workspace_property_suggestions(
        &PropertyQuery::key("AUTHOR"),
        &[],
        &[],
        |request| query_page(&fixtures, &calls, request),
    );
    assert!(values.is_empty());

    let values = current_workspace_property_suggestions(
        &PropertyQuery::key("Author"),
        &[],
        &[],
        |request| query_page(&fixtures, &calls, request),
    );
    assert_eq!(values, ["Ada", "Grace"]);

    let values = current_workspace_property_suggestions(
        &PropertyQuery::key("Tags"),
        &[],
        &["  one  ".into(), "ONE".into(), "three".into()],
        |request| query_page(&fixtures, &calls, request),
    );
    assert_eq!(values, ["one", "three", "two"]);

    let values = current_workspace_property_suggestions(
        &PropertyQuery::key("published"),
        &[],
        &[],
        |request| query_page(&fixtures, &calls, request),
    );
    assert_eq!(values, ["2026-07-14T00:00:00+02:00"]);

    for ignored in ["completed", "priority", "empty"] {
        let values = current_workspace_property_suggestions(
            &PropertyQuery::key(ignored),
            &[],
            &[],
            |request| query_page(&fixtures, &calls, request),
        );
        assert!(values.is_empty(), "{ignored}");
    }

    // Full-width and whitespace/case variants dedupe by NFKC identity while
    // keeping the first trimmed display text.
    let values = current_workspace_property_suggestions(
        &PropertyQuery::key("Author"),
        &[],
        &[
            "  Grace  ".into(),
            "ＡＤＡ".into(),
            "ada".into(),
            "Beta".into(),
            "alpha".into(),
        ],
        |request| query_page(&fixtures, &calls, request),
    );
    assert_eq!(values, ["ＡＤＡ", "alpha", "Beta", "Grace"]);
}

#[test]
fn property_queries_page_by_100_and_request_a_final_empty_page_at_exactly_100() {
    let fixtures: Vec<_> = (0..201)
        .map(|index| {
            fixture(
                &format!("/notes/Match-{index}.md"),
                vec![prop("Status", list(vec![text("  Open  ")]))],
            )
        })
        .chain([
            fixture("/notes/Wrong-key.md", vec![prop("status", text("Open"))]),
            fixture(
                "/notes/Wrong-value.md",
                vec![prop("Status", text("Closed"))],
            ),
        ])
        .collect();
    let calls = RefCell::new(Vec::new());
    let query = PropertyQuery::key("Status").with_value(Scalar::string("open"));
    let matches =
        query_workspace_property_matches(&query, |request| query_page(&fixtures, &calls, request));
    assert_eq!(matches.len(), 201);
    let calls = calls.borrow();
    assert_eq!(
        calls
            .iter()
            .map(|request| (request.offset, request.limit))
            .collect::<Vec<_>>(),
        [(0, 100), (100, 100), (200, 100)]
    );
    assert!(calls.iter().all(|request| {
        request.key == "Status" && request.value == Some(Scalar::string("open"))
    }));

    let fixtures: Vec<_> = (0..100)
        .map(|index| {
            fixture(
                &format!("/notes/Match-{index}.md"),
                vec![prop("tags", list(vec![text("one")]))],
            )
        })
        .collect();
    let calls = RefCell::new(Vec::new());
    let matches = query_workspace_property_matches(&PropertyQuery::key("tags"), |request| {
        query_page(&fixtures, &calls, request)
    });
    assert_eq!(matches.len(), 100);
    assert_eq!(
        calls
            .borrow()
            .iter()
            .map(|request| request.offset)
            .collect::<Vec<_>>(),
        [0, 100]
    );
}

#[test]
fn note_properties_match_exact_keys_lists_scalars_and_query_values() {
    let properties = NoteProperties::from_properties(&[
        prop("Author", list(vec![text("Ada"), text("Grace")])),
        prop("author", text("Lin")),
        prop("State", list(vec![text("open")])),
        prop("published", date("2026-07-14T00:00:00+02:00", false)),
        prop("completed", FrontmatterValue::Boolean(false)),
        prop("priority", FrontmatterValue::Number(3.0)),
        prop("empty", FrontmatterValue::Null),
        prop("details", FrontmatterValue::Unsupported),
        prop(
            "mixed",
            list(vec![text("a"), FrontmatterValue::Number(1.0)]),
        ),
    ]);
    assert_eq!(
        properties.match_query(&PropertyQuery::key("Author")),
        Some(vec![Scalar::string("Ada"), Scalar::string("Grace"),])
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("author")),
        Some(vec![Scalar::string("Lin")])
    );
    assert_eq!(properties.match_query(&PropertyQuery::key("AUTHOR")), None);
    assert_eq!(
        properties.match_query(&PropertyQuery::key("Author").with_value(Scalar::string("  ADA  "))),
        Some(vec![Scalar::string("Ada"), Scalar::string("Grace"),])
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("Author").with_value(Scalar::string("lin"))),
        None
    );
    assert_eq!(
        properties.match_query(
            &PropertyQuery::key("State")
                .with_value(Scalar::string("OPEN"))
                .scalar_only()
        ),
        None
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("State").with_value(Scalar::string("OPEN"))),
        Some(vec![Scalar::string("open")])
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("State").scalar_only()),
        None
    );
    assert_eq!(
        properties.match_query(
            &PropertyQuery::key("published")
                .with_value(Scalar::date(" 2026-07-14T00:00:00+02:00 "))
        ),
        Some(vec![Scalar::date("2026-07-14T00:00:00+02:00")])
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("completed").with_value(Scalar::Boolean(false))),
        Some(vec![Scalar::Boolean(false)])
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("completed").with_value(Scalar::Boolean(true))),
        None
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("priority").with_value(Scalar::Number(3.0))),
        Some(vec![Scalar::Number(3.0)])
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("priority").with_value(Scalar::Number(2.0))),
        None
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("empty").with_value(Scalar::Null)),
        Some(vec![Scalar::Null])
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("details")),
        Some(Vec::new())
    );
    assert_eq!(
        properties.match_query(&PropertyQuery::key("mixed").with_value(Scalar::string("A"))),
        Some(vec![Scalar::string("a"), Scalar::Number(1.0),])
    );

    assert_eq!(
        properties.observations(),
        vec![
            observation("Author", FieldType::List, 1),
            observation("author", FieldType::Text, 1),
            observation("completed", FieldType::Boolean, 1),
            observation("details", FieldType::Unsupported, 1),
            observation("empty", FieldType::Unsupported, 1),
            observation("mixed", FieldType::Unsupported, 1),
            observation("priority", FieldType::Number, 1),
            observation("published", FieldType::DateTime, 1),
            observation("State", FieldType::List, 1),
        ]
    );
    assert_eq!(field_type(&date("2026-07-14", true)), FieldType::Date);
    assert_eq!(
        field_type(&FrontmatterValue::String {
            value: "a\nb".into(),
            multiline: true,
        }),
        FieldType::Unsupported
    );
}

#[test]
fn indexed_documents_are_deduplicated_and_read_in_batches_of_100() {
    let paths: Vec<PathBuf> = (0..205)
        .map(|index| PathBuf::from(format!("/notes/{index}.md")))
        .collect();
    let mut requested = paths.clone();
    requested.push(paths[0].clone());
    requested.push(paths[204].clone());
    let path_refs: Vec<&Path> = requested.iter().map(PathBuf::as_path).collect();
    let calls = RefCell::new(Vec::new());
    let documents = read_indexed_documents(&path_refs, |batch| {
        calls.borrow_mut().push(batch.to_vec());
        batch
            .iter()
            .map(|path| IndexedDocument {
                file: IndexedFile::from_path(path.clone()),
                source: String::new(),
            })
            .collect()
    });
    let calls = calls.borrow();
    assert_eq!(
        calls.iter().map(Vec::len).collect::<Vec<_>>(),
        [100, 100, 5]
    );
    assert_eq!(calls[0][0], paths[0]);
    assert_eq!(calls[1][0], paths[100]);
    assert_eq!(calls[2][0], paths[200]);
    assert_eq!(
        documents
            .iter()
            .map(|document| document.file.path.to_path_buf())
            .collect::<Vec<_>>(),
        paths
    );
}

#[test]
fn current_documents_union_indexed_matches_with_live_markdown_buffers_only() {
    let fixtures = vec![
        fixture("/notes/Indexed.md", vec![prop("type", text("task"))]),
        fixture("/notes/Edited.md", vec![prop("type", text("task"))]),
    ];
    let indexed_path = Path::new("/notes/Indexed.md");
    let edited_path = Path::new("/notes/Edited.md");
    let new_path = Path::new("/notes/New.md");
    let text_path = Path::new("/notes/Fake.txt");
    let buffers = vec![
        OpenBuffer::new(edited_path, "edited source", valid(vec![])),
        OpenBuffer::new(new_path, "new source", valid(vec![])),
        OpenBuffer::new(text_path, "plain", valid(vec![prop("type", text("task"))])),
    ];
    let calls = RefCell::new(Vec::new());
    let read_calls = RefCell::new(Vec::new());
    let query = PropertyQuery::key("type").with_value(Scalar::string("task"));
    let documents = current_workspace_documents(
        &query,
        &buffers,
        Path::new("/notes"),
        |request| query_page(&fixtures, &calls, request),
        |batch| {
            read_calls.borrow_mut().push(batch.to_vec());
            batch
                .iter()
                .filter(|path| path.as_path() != new_path)
                .map(|path| IndexedDocument {
                    file: IndexedFile::from_path(path.clone()),
                    source: format!("disk:{}", display_path(path)),
                })
                .collect()
        },
    );
    let read_calls = read_calls.borrow();
    assert_eq!(
        read_calls[0],
        [
            PathBuf::from("/notes/Indexed.md"),
            PathBuf::from("/notes/Edited.md"),
            PathBuf::from("/notes/New.md"),
        ]
    );
    let by_path: HashMap<PathBuf, &IndexedDocument> = documents
        .iter()
        .map(|document| (document.file.path.to_path_buf(), document))
        .collect();
    assert_eq!(by_path[indexed_path].source, "disk:/notes/Indexed.md");
    assert_eq!(by_path[edited_path].source, "edited source");
    assert_eq!(by_path[new_path].source, "new source");
    assert_eq!(by_path[new_path].file.filename, "New");
    assert_eq!(by_path[new_path].file.relative_path, "New.md");
    assert_eq!(documents.len(), 3);
    assert!(!by_path.contains_key(text_path));
}

#[test]
fn task_priority_is_fixed_and_projects_merge_configured_first_with_fallback() {
    let calls = RefCell::new(Vec::new());
    let config_calls = RefCell::new(0usize);
    let priority = workspace_value_suggestions(
        TASK_PRIORITY_KEY,
        &[],
        &["custom".into()],
        |request| {
            calls.borrow_mut().push(request.clone());
            Vec::new()
        },
        || {
            *config_calls.borrow_mut() += 1;
            Some(vec!["Project".into()])
        },
    );
    assert_eq!(priority, ["high", "medium", "low"]);
    assert!(calls.borrow().is_empty());
    assert_eq!(*config_calls.borrow(), 0);

    let fixtures = vec![fixture(
        "/notes/Project.md",
        vec![prop(
            TASK_PROJECT_KEY,
            list(vec![
                text("research"),
                text("Research  Notes"),
                text("Inbox"),
                text("Zeta"),
            ]),
        )],
    )];
    let calls = RefCell::new(Vec::new());
    let merged = workspace_value_suggestions(
        TASK_PROJECT_KEY,
        &[],
        &[],
        |request| query_page(&fixtures, &calls, request),
        || Some(vec!["Research".into(), "Research notes".into()]),
    );
    assert_eq!(merged, ["Research", "Research notes", "Inbox", "Zeta"]);

    let calls = RefCell::new(Vec::new());
    let configured_order = workspace_value_suggestions(
        TASK_PROJECT_KEY,
        &[],
        &[],
        |request| query_page(&fixtures, &calls, request),
        || Some(vec!["Zeta".into(), "Research".into()]),
    );
    assert_eq!(
        configured_order,
        ["Zeta", "Research", "Inbox", "Research  Notes"]
    );

    let calls = RefCell::new(Vec::new());
    let fallback = workspace_value_suggestions(
        TASK_PROJECT_KEY,
        &[],
        &[],
        |request| query_page(&fixtures, &calls, request),
        || None,
    );
    assert_eq!(fallback, ["Inbox", "research", "Research  Notes", "Zeta"]);

    // Buffer values participate in project suggestions too.
    let path = Path::new("/notes/Draft.md");
    let buffers = vec![OpenBuffer::new(
        path,
        "",
        valid(vec![prop(TASK_PROJECT_KEY, text("  Writing  "))]),
    )];
    let calls = RefCell::new(Vec::new());
    let buffered = workspace_value_suggestions(
        TASK_PROJECT_KEY,
        &buffers,
        &[],
        |request| query_page(&fixtures, &calls, request),
        || None,
    );
    assert_eq!(
        buffered,
        ["Inbox", "research", "Research  Notes", "Writing", "Zeta"]
    );
}

#[test]
fn non_markdown_buffers_are_ignored_by_suggestions_and_field_overlays() {
    let markdown_path = Path::new("/notes/Real.md");
    let text_path = Path::new("/notes/Fake.txt");
    let buffers = vec![
        OpenBuffer::new(markdown_path, "", valid(vec![prop("Author", text("Ada"))])),
        OpenBuffer::new(text_path, "", valid(vec![prop("Author", text("Wrong"))])),
    ];
    let values = current_workspace_property_suggestions(
        &PropertyQuery::key("Author"),
        &buffers,
        &[],
        |_| Vec::new(),
    );
    assert_eq!(values, ["Ada"]);
    let observations = current_workspace_frontmatter_fields(&buffers, Vec::new, |paths| {
        assert_eq!(paths, &[markdown_path]);
        Vec::new()
    });
    assert_eq!(
        observations,
        vec![observation("Author", FieldType::Text, 1)]
    );
}

#[test]
fn property_scope_preserves_authored_keys_typed_values_and_quoted_source_offsets() {
    let source = "---\r\nnote: true\r\n'プロジェクト': [Café, CAFÉ, field]\r\nsize: 42\r\ndate: 2026-03-04\r\nblank: null\r\nunfinished:\r\n---\r\nBody";
    let header = obim_native_editor::frontmatter::parse(source);
    let tags = PropertyQuery::key("プロジェクト").with_value(Scalar::string("cafe\u{301}"));
    assert_eq!(tags.field_offset(&header), source.find("'プロジェクト'"));
    assert_eq!(
        field_values(&header.fields[1]),
        [Scalar::string("Café"), Scalar::string("field")]
    );
    for (key, value) in [
        ("note", Scalar::Boolean(true)),
        ("size", Scalar::Number(42.)),
        ("date", Scalar::date("2026-03-04")),
        ("blank", Scalar::Null),
    ] {
        let query = PropertyQuery::key(key).with_value(value);
        assert_eq!(query.field_offset(&header), source.find(key));
        let values = field_values(header.fields.iter().find(|f| f.key == key).unwrap());
        assert_eq!(values.first(), query.value.as_ref());
    }
    for query in [
        PropertyQuery::key("Size"),
        PropertyQuery::key("size").with_value(Scalar::string("42")),
        PropertyQuery::key("date").with_value(Scalar::string("2026-03-04")),
        PropertyQuery::key("note").with_value(Scalar::Boolean(false)),
        PropertyQuery::key("blank").with_value(Scalar::string("")),
        PropertyQuery::key("unfinished").with_value(Scalar::Null),
    ] {
        assert_eq!(query.field_offset(&header), None);
    }
    let changed = obim_native_editor::frontmatter::parse("---\n'プロジェクト': field\n---\nCafé");
    assert_eq!(tags.field_offset(&changed), None);
}

#[test]
fn property_scope_excerpt_shows_the_matched_tag_even_at_the_end_of_a_long_list() {
    let values = ["one", "two", "three", "four", "five", "Café"].map(Scalar::string);
    let query = PropertyQuery::key("tags");
    assert_eq!(
        caption(&query, &values),
        "tags · “one”, “two”, “three”, “four” +2"
    );
    let query = query.with_value(Scalar::string("CAFE\u{301}"));
    assert_eq!(caption(&query, &values), "tags · “Café”");
}

mod render;

use std::{collections::BTreeSet, num::NonZeroU64};

use gpui_kit::{
    AppContext, Context, Entity, EventEmitter, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
};

use giligili::{
    bilibili::{
        Api, RequestError,
        space::{
            SpaceClient,
            relations::{
                FollowGroup, FollowOrder, GroupId, RelationEdit, RelationList, RelationPage,
                Relationship, ReportContent, ReportReason,
            },
        },
    },
    history::BlockedAuthor,
};

use crate::{
    LocalHistory,
    space_view::member_client,
    ui::{Load, Palette},
};

pub enum RelationsEvent {
    OpenSpace(NonZeroU64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Following,
    Fans,
    Mutual,
    Blacklist,
    Hidden,
}

enum Following {
    All,
    Group(GroupId),
    Search(String),
}

struct Listing {
    page: NonZeroU64,
    data: Load<RelationPage>,
}

struct Status {
    relationship: Relationship,
    followed_by: Result<bool, RequestError>,
}

enum Editor {
    GroupName(Option<GroupId>),
    Assign {
        uid: NonZeroU64,
        name: String,
        choices: Load<BTreeSet<GroupId>>,
    },
    Report {
        content: BTreeSet<ReportContent>,
        reason: Option<ReportReason>,
    },
    Confirm {
        action: &'static str,
        subject: String,
        change: RelationEdit,
    },
    FollowTime,
}

pub struct RelationsView {
    uid: NonZeroU64,
    viewer: Option<NonZeroU64>,
    name: String,
    counts: (Option<u64>, Option<u64>),
    palette: Palette,
    panel: Option<Panel>,
    show_profile: bool,
    following: Following,
    order: FollowOrder,
    listing: Option<Listing>,
    status: Option<Load<Status>>,
    groups: Option<Load<Vec<FollowGroup>>>,
    hidden: Result<Vec<BlockedAuthor>, String>,
    managing_groups: bool,
    editor: Option<Editor>,
    notice: Option<String>,
    search_input: Entity<InputState>,
    name_input: Entity<InputState>,
    _input_events: [Subscription; 2],
    status_request: Option<Task<()>>,
    count_request: Option<Task<()>>,
    list_request: Option<Task<()>>,
    group_request: Option<Task<()>>,
    assignment_request: Option<Task<()>>,
    pending: Option<Task<()>>,
}

impl EventEmitter<RelationsEvent> for RelationsView {}

impl RelationsView {
    pub fn new(
        uid: NonZeroU64,
        viewer: Option<NonZeroU64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索我的关注"));
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("关注分组名称"));
        let search = cx.subscribe(&search_input, |view, _, event, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.search_following(cx);
            }
        });
        let name = cx.subscribe(&name_input, |view, _, event, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.save_group_name(cx);
            }
        });
        Self {
            uid,
            viewer,
            name: format!("UID {uid}"),
            counts: (None, None),
            palette: Palette::LIGHT,
            panel: None,
            show_profile: true,
            following: Following::All,
            order: FollowOrder::Recent,
            listing: None,
            status: None,
            groups: None,
            hidden: Self::read_hidden(cx),
            managing_groups: false,
            editor: None,
            notice: None,
            search_input,
            name_input,
            _input_events: [search, name],
            status_request: None,
            count_request: None,
            list_request: None,
            group_request: None,
            assignment_request: None,
            pending: None,
        }
    }

    pub fn for_blacklist(uid: NonZeroU64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self::new(uid, Some(uid), window, cx);
        view.show_profile = false;
        view.panel = Some(Panel::Blacklist);
        view.load_page(NonZeroU64::MIN, cx);
        view
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }

    pub fn set_counts(
        &mut self,
        following: Option<u64>,
        followers: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if self.counts != (following, followers) {
            self.counts = (following, followers);
            cx.notify();
        }
    }

    pub fn set_name(&mut self, name: &str, cx: &mut Context<Self>) {
        if !name.trim().is_empty() && self.name != name {
            self.name = name.into();
            cx.notify();
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.hidden = Self::read_hidden(cx);
        if self.pending.is_none() {
            if self.status_request.is_none() {
                self.load_status(cx);
            }
            if self.count_request.is_none() && self.counts != (None, None) {
                self.load_counts(cx);
            }
            if self.group_request.is_none() && self.panel == Some(Panel::Following) && self.is_own()
            {
                self.load_groups(cx);
            }
            if self.list_request.is_none() {
                self.load_page(self.current_page(), cx);
            }
        }
        cx.notify();
    }

    fn is_own(&self) -> bool {
        self.viewer == Some(self.uid)
    }

    fn read_hidden(cx: &Context<Self>) -> Result<Vec<BlockedAuthor>, String> {
        cx.global::<LocalHistory>().store().and_then(|store| {
            store
                .blocked_authors()
                .map_err(|error| error.to_string())
        })
    }

    fn has_hidden(&self, uid: NonZeroU64) -> bool {
        self.hidden
            .as_ref()
            .is_ok_and(|users| users.iter().any(|user| user.uid == uid))
    }

    fn set_hidden(&mut self, uid: NonZeroU64, name: &str, hidden: bool, cx: &mut Context<Self>) {
        let result = cx.global::<LocalHistory>().store().and_then(|store| {
            let result = if hidden {
                store.block_author(uid, name)
            } else {
                store.unblock_author(uid)
            };
            result.map_err(|error| error.to_string())
        });
        self.notice = match result {
            Ok(()) => {
                self.hidden = Self::read_hidden(cx);
                Some(
                    if hidden {
                        "已本地屏蔽。"
                    } else {
                        "已解除本地屏蔽。"
                    }
                    .into(),
                )
            }
            Err(error) => Some(error),
        };
        cx.notify();
    }

    fn select_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        self.close_editor(cx);
        self.list_request = None;
        self.listing = None;
        if self.panel == Some(panel) {
            self.panel = None;
        } else {
            self.panel = Some(panel);
            if panel == Panel::Following && self.is_own() && self.groups.is_none() {
                self.load_groups(cx);
            }
            if panel == Panel::Hidden {
                self.hidden = Self::read_hidden(cx);
            }
            self.load_page(NonZeroU64::MIN, cx);
        }
        cx.notify();
    }

    fn load_status(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.viewer.filter(|owner| *owner != self.uid) else {
            return;
        };
        let target = self.uid;
        self.status = Some(Load::Loading);
        self.status_request = Some(self.request(
            cx,
            move |client| {
                Ok(Status {
                    relationship: client.relationship(owner, target)?,
                    followed_by: client.followed_by(owner, target),
                })
            },
            |view, result, cx| {
                view.status_request = None;
                view.status = Some(result.into());
                cx.notify();
            },
        ));
        cx.notify();
    }

    fn load_counts(&mut self, cx: &mut Context<Self>) {
        let uid = self.uid;
        self.count_request = Some(self.request(
            cx,
            move |client| client.relationship_counts(uid),
            |view, result, cx| {
                view.count_request = None;
                if let Ok((following, followers)) = result {
                    view.set_counts(Some(following), Some(followers), cx);
                }
            },
        ));
    }

    fn load_groups(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.viewer else { return };
        self.groups = Some(Load::Loading);
        self.group_request = Some(self.request(
            cx,
            move |client| client.follow_groups(owner),
            |view, result, cx| {
                view.group_request = None;
                view.groups = Some(result.into());
                cx.notify();
            },
        ));
        cx.notify();
    }

    fn current_page(&self) -> NonZeroU64 {
        self.listing
            .as_ref()
            .map_or(NonZeroU64::MIN, |list| list.page)
    }

    fn relation_list(&self) -> Option<RelationList> {
        Some(match self.panel? {
            Panel::Following => match &self.following {
                Following::All => RelationList::Following {
                    uid: self.uid,
                    order: self.order,
                },
                Following::Group(group) => RelationList::Group {
                    owner: self.uid,
                    group: *group,
                    order: self.order,
                },
                Following::Search(name) => RelationList::SearchFollowing {
                    owner: self.uid,
                    name: name.clone(),
                },
            },
            Panel::Fans => RelationList::Fans(self.uid),
            Panel::Mutual => RelationList::Mutual(self.uid),
            Panel::Blacklist => RelationList::Blacklist,
            Panel::Hidden => return None,
        })
    }

    fn load_page(&mut self, page: NonZeroU64, cx: &mut Context<Self>) {
        let Some(list) = self.relation_list() else {
            return;
        };
        self.listing = Some(Listing {
            page,
            data: Load::Loading,
        });
        self.list_request = Some(self.request(
            cx,
            move |client| client.relation_list(&list, page),
            |view, result, cx| {
                view.list_request = None;
                if let Some(list) = &mut view.listing {
                    list.data = result.into();
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    fn set_following(&mut self, filter: Following, cx: &mut Context<Self>) {
        if self.pending.is_none() {
            self.close_editor(cx);
            self.following = filter;
            self.managing_groups = false;
            self.load_page(NonZeroU64::MIN, cx);
        }
    }

    fn search_following(&mut self, cx: &mut Context<Self>) {
        if self.is_own() && self.panel == Some(Panel::Following) {
            let name = self.search_input.read(cx).value().trim().to_string();
            let filter = if name.is_empty() {
                Following::All
            } else {
                Following::Search(name)
            };
            self.set_following(filter, cx);
        }
    }

    fn change_order(&mut self, order: FollowOrder, cx: &mut Context<Self>) {
        if self.pending.is_none() && self.order != order {
            self.close_editor(cx);
            self.order = order;
            self.load_page(NonZeroU64::MIN, cx);
        }
    }

    fn edit_name(
        &mut self,
        group: Option<GroupId>,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_editor(Editor::GroupName(group), cx);
        self.name_input.update(cx, |input, cx| {
            input.set_value(name.to_string(), window, cx);
            input.focus(window, cx);
        });
    }

    fn save_group_name(&mut self, cx: &mut Context<Self>) {
        if let Some(Editor::GroupName(group)) = &self.editor {
            let name = self.name_input.read(cx).value().to_string();
            let edit = match group {
                Some(id) => RelationEdit::RenameGroup(*id, name),
                None => RelationEdit::CreateGroup(name),
            };
            self.run_edit(edit, cx);
        }
    }

    fn open_assignment(&mut self, uid: NonZeroU64, name: String, cx: &mut Context<Self>) {
        let Some(owner) = self.viewer else { return };
        self.open_editor(
            Editor::Assign {
                uid,
                name,
                choices: Load::Loading,
            },
            cx,
        );
        if self.groups.is_none() {
            self.load_groups(cx);
        }
        self.assignment_request = Some(self.request(
            cx,
            move |client| {
                let relation = client.relationship(owner, uid)?;
                if !relation.follows() {
                    return Err(RequestError::Unavailable("请先关注此用户。".into()));
                }
                Ok(relation
                    .groups()
                    .iter()
                    .copied()
                    .filter(|id| id.is_custom())
                    .collect())
            },
            |view, result, cx| {
                view.assignment_request = None;
                if let Some(Editor::Assign { choices, .. }) = &mut view.editor {
                    *choices = result.into();
                }
                cx.notify();
            },
        ));
    }

    fn open_editor(&mut self, editor: Editor, cx: &mut Context<Self>) {
        self.assignment_request = None;
        self.editor = Some(editor);
        self.notice = None;
        cx.notify();
    }

    fn close_editor(&mut self, cx: &mut Context<Self>) {
        self.assignment_request = None;
        self.editor = None;
        cx.notify();
    }

    fn run_edit(&mut self, edit: RelationEdit, cx: &mut Context<Self>) {
        let Some(owner) = self.viewer else { return };
        if self.pending.is_some() {
            return;
        }
        let deleted_current_group = matches!(
            (&edit, &self.following),
            (RelationEdit::DeleteGroup(deleted), Following::Group(current)) if deleted == current
        );
        let report = matches!(edit, RelationEdit::Report { .. });
        let refresh_counts = matches!(edit, RelationEdit::Relationship(..));
        self.notice = None;
        self.pending = Some(self.request(
            cx,
            move |client| client.edit_relations(owner, edit),
            move |view, result, cx| {
                view.pending = None;
                match result {
                    Ok(()) => {
                        view.close_editor(cx);
                        view.notice = Some(
                            if report {
                                "举报已提交。"
                            } else {
                                "已保存。"
                            }
                            .into(),
                        );
                        if !report && view.show_profile {
                            if deleted_current_group {
                                view.following = Following::All;
                            }
                            view.load_status(cx);
                            if refresh_counts {
                                view.load_counts(cx);
                            }
                            if view.groups.is_some() {
                                view.load_groups(cx);
                            }
                        }
                        if !report {
                            let page = if deleted_current_group {
                                NonZeroU64::MIN
                            } else {
                                view.current_page()
                            };
                            view.load_page(page, cx);
                        }
                    }
                    Err(error) => view.notice = Some(error.to_string()),
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    fn request<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        run: impl FnOnce(SpaceClient) -> Result<T, RequestError> + Send + 'static,
        finish: impl FnOnce(&mut Self, Result<T, RequestError>, &mut Context<Self>) + 'static,
    ) -> Task<()> {
        let api = cx.global::<Api>().clone();
        let viewer = self.viewer;
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let client = member_client(api)?;
                    if client.uid() != viewer {
                        return Err(RequestError::Unavailable(
                            "主账号已切换，请重新打开用户主页。".into(),
                        ));
                    }
                    run(client)
                })
                .await;
            let _ = view.update(cx, |view, cx| finish(view, result, cx));
        })
    }
}

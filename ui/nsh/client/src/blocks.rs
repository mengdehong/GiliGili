use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    feed::Reader,
    search::SearchPage,
    space::relations::{RelationEdit, RelationList, RelationshipChange},
};
use std::{
    collections::{BTreeSet, HashSet},
    num::NonZeroU64,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Local,
    Search,
    Platform(NonZeroU64),
}

pub struct List {
    pub rows: Vec<(NonZeroU64, String)>,
    pub more: bool,
}

fn failure(_: impl std::fmt::Display) -> RequestError {
    RequestError::Retryable("无法读写本机屏蔽名单，请重试。".into())
}

fn search(app: &Application) -> Result<Vec<NonZeroU64>, RequestError> {
    app.history()
        .map_err(failure)?
        .search_blocked_users()
        .map_err(failure)
}

pub fn filter_search(
    app: &Application,
    mut result: SearchPage,
) -> Result<SearchPage, RequestError> {
    if result.items.iter().any(|item| item.uid.is_some()) {
        let blocked: HashSet<_> = search(app)?.into_iter().collect();
        result
            .items
            .retain(|item| item.uid.is_none_or(|id| !blocked.contains(&id)));
    }
    Ok(result)
}

pub fn platform(app: &Application) -> Result<HashSet<NonZeroU64>, RequestError> {
    let reader = Reader::selected(app, Purpose::Main)?;
    let set = reader.blocked_creators(app)?;
    app.verify_reader(
        Purpose::Main,
        reader.uid().map_or(Identity::Guest, Identity::Saved),
    )?;
    Ok(set)
}

fn account(
    app: &Application,
    actor: NonZeroU64,
) -> Result<app_core::space::SpaceClient, RequestError> {
    let client = app.space_client()?;
    if client.uid() != Some(actor) {
        return Err(RequestError::SignIn(
            "主账号已变化，请重新打开名单。".into(),
        ));
    }
    Ok(client)
}

impl Scope {
    pub fn list(self, app: &Application, page: NonZeroU64) -> Result<List, RequestError> {
        match self {
            Self::Local => Ok(List {
                rows: crate::creator::blocked(app)?.into_iter().collect(),
                more: false,
            }),
            Self::Search => Ok(List {
                rows: search(app)?
                    .into_iter()
                    .map(|uid| (uid, format!("UID {uid}")))
                    .collect(),
                more: false,
            }),
            Self::Platform(actor) => {
                let response =
                    account(app, actor)?.relation_list(&RelationList::Blacklist, page)?;
                app.verify_reader(Purpose::Main, Identity::Saved(actor))?;
                Ok(List {
                    rows: response
                        .users
                        .into_iter()
                        .map(|user| (user.uid, user.name))
                        .collect(),
                    more: response.has_more,
                })
            }
        }
    }

    pub fn set(
        self,
        app: &Application,
        uid: NonZeroU64,
        blocked: bool,
    ) -> Result<(), RequestError> {
        match self {
            Self::Search => app
                .history()
                .map_err(failure)?
                .set_search_user_blocked(uid, blocked)
                .map_err(failure),
            Self::Local if blocked => app
                .history()
                .map_err(failure)?
                .import_blocked_authors(&BTreeSet::from([uid]))
                .map(|_| ())
                .map_err(failure),
            Self::Local => crate::creator::unhide(app, uid),
            Self::Platform(actor) => {
                if actor == uid {
                    return Err(RequestError::Unavailable("不能将自己加入黑名单。".into()));
                }
                let change = if blocked {
                    RelationshipChange::Block
                } else {
                    RelationshipChange::Unblock
                };
                account(app, actor)?
                    .edit_relations(actor, RelationEdit::Relationship(uid, change))?;
                app.verify_reader(Purpose::Main, Identity::Saved(actor))
            }
        }
    }
}

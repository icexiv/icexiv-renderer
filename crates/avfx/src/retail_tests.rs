//! Synchronous test-only access to versioned retail DAT offsets.
use icexiv_data::sqpack::{PackSource, ReadAt, SqPack};
use std::{
    future::Future,
    io::{self, Read, Seek, SeekFrom},
    path::PathBuf,
    pin::pin,
    task::{Context, Poll, Waker},
};

struct Game(PathBuf);
struct Dat(std::fs::File, u64);

impl PackSource for Game {
    type Error = io::Error;
    type File = Dat;
    async fn open(&self, path: &str) -> io::Result<Option<Dat>> {
        let f = std::fs::File::open(self.0.join(path))?;
        let len = f.metadata()?.len();
        Ok(Some(Dat(f, len)))
    }
}

impl ReadAt for Dat {
    type Error = io::Error;
    fn len(&self) -> u64 {
        self.1
    }
    async fn read_at(&self, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        let mut reader = &self.0;
        reader.seek(SeekFrom::Start(offset))?;
        let mut data = vec![0; length];
        reader.read_exact(&mut data)?;
        Ok(data)
    }
}

pub(crate) fn file(archive: &str, offset: u64) -> crate::AvfxFile {
    let root = PathBuf::from(std::env::var_os("XIV_GAME_DIR").expect("retail game directory"));
    let game = SqPack::new(Game(root.join("sqpack")));
    let mut task = pin!(game.read_entry(archive, offset));
    let Poll::Ready(bytes) = task.as_mut().poll(&mut Context::from_waker(Waker::noop())) else {
        unreachable!("synchronous DAT source");
    };
    crate::AvfxFile::parse(&bytes.unwrap()).unwrap()
}
